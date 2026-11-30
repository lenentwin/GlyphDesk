use crate::engine::{GLOW_COLUMNS, GlowShape, GlyphPreset, Layers, Resolution, TOP_COLUMNS, TopLayer};
use crate::media::{self, Cancel, Format, Result, Scene, Source, Temporary, Tools};
use crate::ui::{ExportScope, Lane};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

const STATE_NAME: &str = "session-v1.txt";
const MAX_STATE_BYTES: u64 = 1024 * 1024;
const INVALID: &str = "Файл сохранённых настроек повреждён.";

#[derive(Clone)]
pub struct Composition {
    pub scene: Scene,
    pub layers: Layers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseBehavior {
    #[default]
    TrayWithWallpaper,
    AlwaysTray,
    Exit,
}

impl CloseBehavior {
    pub const ALL: [Self; 3] = [Self::TrayWithWallpaper, Self::AlwaysTray, Self::Exit];

    pub fn label(self) -> &'static str {
        match self {
            Self::TrayWithWallpaper => "В трей, если включены обои",
            Self::AlwaysTray => "Всегда сворачивать в трей",
            Self::Exit => "Завершать работу",
        }
    }

    pub fn keeps_running(self, wallpaper_running: bool) -> bool {
        self == Self::AlwaysTray || self == Self::TrayWithWallpaper && wallpaper_running
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub show_editor_on_login: bool,
    pub restore_wallpaper: bool,
    pub pause_fullscreen: bool,
    pub close_behavior: CloseBehavior,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_editor_on_login: false,
            restore_wallpaper: true,
            pause_fullscreen: true,
            close_behavior: CloseBehavior::default(),
        }
    }
}

pub struct Session {
    pub editor: Composition,
    pub wallpaper: Option<Composition>,
    pub lane: Lane,
    pub format: Format,
    pub scope: ExportScope,
    pub colors: [u32; 16],
    pub original: bool,
    pub preferences: Preferences,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            editor: Composition {
                scene: Scene { front: Source::demo(), glow: None },
                layers: Layers::default(),
            },
            wallpaper: None,
            lane: Lane::Top,
            format: Format::Mp4,
            scope: ExportScope::Composite,
            colors: [0x00ffffff; 16],
            original: false,
            preferences: Preferences::default(),
        }
    }
}

pub struct Store {
    root: PathBuf,
    _lock: File,
}

impl Store {
    pub fn open(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        let lock = OpenOptions::new().write(true).create(true).truncate(false)
            .share_mode(0).open(root.join("session.lock"))?;
        Ok(Self { root, _lock: lock })
    }

    pub fn imports(&self) -> PathBuf { self.root.join("imports") }

    pub fn lock_screen_frames(&self) -> PathBuf { self.root.join("lock-screen") }

    pub fn load(&self) -> Result<Session> {
        let file = match File::open(self.root.join(STATE_NAME)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Session::default()),
            Err(error) => return Err(error.to_string()),
        };
        let mut text = String::new();
        file.take(MAX_STATE_BYTES + 1).read_to_string(&mut text).map_err(|error| error.to_string())?;
        if text.len() as u64 > MAX_STATE_BYTES { return Err(INVALID.into()); }

        let fields: HashMap<_, _> = text.lines().filter_map(|line| line.split_once('=')).collect();
        let field = |name: &str| fields.get(name).copied().ok_or_else(|| INVALID.to_owned());
        let imports = self.imports();
        let composition = |name: &str| -> Result<Composition> {
            let mut layers = read_layers(field(&format!("{name}.layers"))?)?;
            if let Some(value) = fields.get(format!("{name}.crop_custom").as_str()) {
                layers.crop_custom = value.parse().unwrap_or(true);
            }
            Ok(Composition {
                scene: Scene {
                    front: read_source(field(&format!("{name}.front"))?, &imports)?,
                    glow: match field(&format!("{name}.glow"))? {
                        "-" => None,
                        value => Some(read_source(value, &imports)?),
                    },
                },
                layers,
            })
        };
        let mut colors = [0; 16];
        let mut palette = field("colors")?.split('|');
        for color in &mut colors { *color = read_value(&mut palette)?; }
        let default = Preferences::default();
        let flag = |name, fallback| fields.get(name).and_then(|value| value.parse().ok()).unwrap_or(fallback);
        Ok(Session {
            editor: composition("editor")?,
            wallpaper: match field("wallpaper")? {
                "true" => Some(composition("wallpaper")?),
                "false" => None,
                _ => return Err(INVALID.into()),
            },
            lane: choice([Lane::Top, Lane::Glow], field("lane")?.parse().ok())?,
            scope: choice([ExportScope::Composite, ExportScope::Top, ExportScope::Glow], field("scope")?.parse().ok())?,
            format: Format::ALL.into_iter().find(|format| Some(format.extension()) == fields.get("format").copied())
                .ok_or_else(|| INVALID.to_owned())?,
            colors,
            original: field("original")?.parse().map_err(|_| INVALID.to_owned())?,
            preferences: Preferences {
                show_editor_on_login: flag("app.show_editor_on_login", default.show_editor_on_login),
                restore_wallpaper: flag("app.restore_wallpaper", default.restore_wallpaper),
                pause_fullscreen: flag("app.pause_fullscreen", default.pause_fullscreen),
                close_behavior: fields.get("app.close_behavior").and_then(|value| value.parse::<usize>().ok())
                    .and_then(|index| CloseBehavior::ALL.get(index).copied()).unwrap_or_default(),
            },
        })
    }

    pub fn save(&self, session: &Session) -> Result<()> {
        let mut text = String::new();
        writeln!(text, "lane={}\nscope={}\nformat={}\noriginal={}\nwallpaper={}",
            session.lane as u8, session.scope as u8, session.format.extension(),
            session.original, session.wallpaper.is_some()).unwrap();
        let colors = session.colors.map(|color| color.to_string()).join("|");
        writeln!(text, "colors={colors}").unwrap();
        let app = session.preferences;
        writeln!(text, "app.show_editor_on_login={}\napp.restore_wallpaper={}\napp.pause_fullscreen={}\napp.close_behavior={}",
            app.show_editor_on_login, app.restore_wallpaper, app.pause_fullscreen, app.close_behavior as u8).unwrap();
        write_composition(&mut text, "editor", &session.editor)?;
        if let Some(wallpaper) = &session.wallpaper {
            write_composition(&mut text, "wallpaper", wallpaper)?;
        }

        let path = self.root.join(STATE_NAME);
        let temporary = Temporary::beside(&path, "state")?;
        let mut file = File::create(&temporary.path).map_err(|error| error.to_string())?;
        file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).map_err(|error| error.to_string())?;
        drop(file);
        temporary.commit(&path)
    }

    pub fn prune_imports(&self, session: &Session) {
        let imports = self.imports();
        // Do not traverse a redirected directory or remove anything besides managed copies.
        if !fs::symlink_metadata(&imports).is_ok_and(|info| info.is_dir() && info.file_attributes() & 0x400 == 0) {
            return;
        }
        let Ok(entries) = fs::read_dir(&imports) else { return; };
        let retained: Vec<_> = std::iter::once(&session.editor)
            .chain(session.wallpaper.as_ref()).flat_map(|composition| composition.scene.sources())
            .filter_map(|source| source.path.as_ref()?.file_name()).collect();
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_str().is_some_and(valid_asset_name)
                && !retained.contains(&name.as_os_str())
                && entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    pub fn is_import_path(&self, path: &Path) -> bool {
        path.starts_with(self.imports())
            || path.parent().and_then(|parent| fs::canonicalize(parent).ok())
                .zip(fs::canonicalize(self.imports()).ok())
                .is_some_and(|(parent, imports)| parent.starts_with(imports))
    }
}

pub struct Import {
    pub source: Source,
    keep: bool,
}

impl Import {
    pub fn read(imports: &Path, path: PathBuf, tools: &Tools, cancel: &Cancel) -> Result<Self> {
        cancel.check()?;
        if !path.is_file() { return Err("Выберите один файл с изображением или видео.".into()); }
        // Keep the source stable between probing and copying it to the library.
        let mut input = OpenOptions::new().read(true).share_mode(1).open(&path)
            .map_err(|error| format!("Не удалось открыть исходный файл. {error}"))?;
        let mut source = media::probe(path.clone(), tools, cancel)?;
        let copy = || -> Result<Self> {
            fs::create_dir_all(imports).map_err(|error| error.to_string())?;
            let cached = imports.join(format!("{}.media", media::unique_name()));
            let file = File::create_new(&cached).map_err(|error| error.to_string())?;
            source.original_path = Some(path);
            source.path = Some(cached);
            let import = Self { source, keep: false };
            let mut output = file;
            let mut buffer = vec![0; 1024 * 1024];
            loop {
                cancel.check()?;
                let count = input.read(&mut buffer).map_err(|error| error.to_string())?;
                if count == 0 { break; }
                output.write_all(&buffer[..count]).map_err(|error| error.to_string())?;
            }
            output.sync_all().map_err(|error| error.to_string())?;
            cancel.check()?;
            Ok(import)
        };
        copy().map_err(|error| format!("Не удалось сохранить копию файла. {error}"))
    }

    pub fn retain(mut self) { self.keep = true; }
}

impl Drop for Import {
    fn drop(&mut self) {
        if !self.keep {
            if let Some(path) = &self.source.path { let _ = fs::remove_file(path); }
        }
    }
}

fn valid_asset_name(name: &str) -> bool {
    name.strip_suffix(".media").and_then(|stem| stem.split_once('-')).is_some_and(|(pid, timestamp)| {
        !pid.is_empty() && !timestamp.is_empty()
            && pid.bytes().all(|c| c.is_ascii_digit())
            && timestamp.bytes().all(|c| c.is_ascii_digit())
    })
}

fn encode_path(path: &OsStr) -> String {
    let mut text = String::new();
    for unit in path.encode_wide() { write!(text, "{unit:04x}").unwrap(); }
    text
}

fn decode_path(text: &str) -> Option<PathBuf> {
    if !text.is_ascii() || text.len() % 4 != 0 { return None; }
    let units = (0..text.len()).step_by(4)
        .map(|i| u16::from_str_radix(&text[i..i + 4], 16).ok().filter(|unit| *unit != 0))
        .collect::<Option<Vec<_>>>()?;
    let path = PathBuf::from(OsString::from_wide(&units));
    path.is_absolute().then_some(path)
}

fn write_source(source: &Source) -> Result<String> {
    let Some(path) = source.path.as_ref() else { return Ok("demo".into()); };
    let asset = path.file_name().and_then(OsStr::to_str).filter(|name| valid_asset_name(name))
        .ok_or_else(|| "Не найдена сохранённая копия источника.".to_owned())?;
    let original = encode_path(source.display_path().unwrap().as_os_str());
    Ok(format!("{asset}|{original}|{}|{}|{}|{}|{}|{}|{}",
        source.width, source.height, source.ratio, source.fps, source.duration.unwrap_or(0.0),
        source.still, source.codec))
}

fn read_source(text: &str, imports: &Path) -> Result<Source> {
    if text == "demo" { return Ok(Source::demo()); }
    let mut fields = text.split('|');
    let asset = fields.next().filter(|name| valid_asset_name(name)).ok_or_else(|| INVALID.to_owned())?;
    let original = fields.next().and_then(decode_path).ok_or_else(|| INVALID.to_owned())?;
    let width = read_value(&mut fields)?;
    let height = read_value(&mut fields)?;
    let ratio: f64 = read_value(&mut fields)?;
    let fps: f64 = read_value(&mut fields)?;
    let duration: f64 = read_value(&mut fields)?;
    let still = read_value(&mut fields)?;
    let codec = fields.next().filter(|value| !value.is_empty()).ok_or_else(|| INVALID.to_owned())?;
    if width == 0 || height == 0 || !ratio.is_finite() || ratio <= 0.0 || !fps.is_finite()
        || fps <= 0.0 || !duration.is_finite() || duration < 0.0
    {
        return Err(INVALID.into());
    }
    Ok(Source {
        path: Some(imports.join(asset)), original_path: Some(original), width, height, ratio, fps,
        duration: (duration > 0.0).then_some(duration), still, codec: codec.to_owned(),
    })
}

fn write_composition(output: &mut String, key: &str, value: &Composition) -> Result<()> {
    let top = write_source(&value.scene.front)?;
    let glow = value.scene.glow.as_ref().map(write_source).transpose()?.unwrap_or_else(|| "-".into());
    let layers = value.layers;
    writeln!(output, "{key}.front={top}\n{key}.glow={glow}").unwrap();
    let preset = Resolution::ALL.iter().position(|&preset| preset == layers.resolution).unwrap_or(1);
    write!(output, "{key}.layers={}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        layers.top as u8, layers.columns, layers.colored, layers.preset as u8, layers.top_color,
        layers.top_opacity, layers.glow, layers.shape.code(), layers.glow_columns, layers.glow_color,
        layers.glow_opacity, preset).unwrap();
    if let Resolution::Custom(width, height) = layers.resolution {
        write!(output, "|{width}x{height}").unwrap();
    }
    output.push('\n');
    writeln!(output, "{key}.crop_custom={}", layers.crop_custom).unwrap();
    Ok(())
}

fn read_layers(text: &str) -> Result<Layers> {
    let mut fields = text.split('|');
    let mut settings = Layers {
        top: choice([TopLayer::Ascii, TopLayer::Video], read_value(&mut fields).ok())?,
        columns: read_value(&mut fields)?,
        colored: read_value(&mut fields)?,
        preset: choice(GlyphPreset::ALL, read_value(&mut fields).ok())?,
        top_color: read_value(&mut fields)?,
        top_opacity: read_value(&mut fields)?,
        glow: read_value(&mut fields)?,
        shape: GlowShape::from_code(read_value(&mut fields)?).ok_or_else(|| INVALID.to_owned())?,
        glow_columns: read_value(&mut fields)?,
        glow_color: read_value(&mut fields)?,
        glow_opacity: read_value(&mut fields)?,
        resolution: match fields.next() {
            None => Resolution::default(),
            Some(value) => choice(Resolution::ALL, value.parse().ok())?,
        },
        crop_custom: true,
    };
    if let Some(custom) = fields.next() {
        let (width, height) = custom.split_once('x').ok_or_else(|| INVALID.to_owned())?;
        settings.resolution = width.parse().ok().zip(height.parse().ok())
            .and_then(|(width, height)| Resolution::custom(width, height))
            .ok_or_else(|| INVALID.to_owned())?;
    }
    if !(TOP_COLUMNS.0..=TOP_COLUMNS.1).contains(&settings.columns)
        || !(GLOW_COLUMNS.0..=GLOW_COLUMNS.1).contains(&settings.glow_columns)
        || settings.top_opacity > 100 || settings.glow_opacity > 100
    {
        return Err(INVALID.into());
    }
    Ok(settings)
}

fn read_value<'a, T: FromStr>(fields: &mut impl Iterator<Item = &'a str>) -> Result<T> {
    fields.next().and_then(|value| value.parse().ok()).ok_or_else(|| INVALID.to_owned())
}

fn choice<T: Copy, const N: usize>(items: [T; N], index: Option<usize>) -> Result<T> {
    index.and_then(|index| items.get(index)).copied().ok_or_else(|| INVALID.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_editor_and_applied_wallpaper_independently() {
        let root = Path::new(env!("OUT_DIR")).join(format!("glyphdesk-state-{}", media::unique_name()));
        let store = Store::open(root.clone()).unwrap();
        assert!(Store::open(root.clone()).is_err());
        assert!(store.load().unwrap().editor.scene.front.path.is_none());
        assert_eq!(store.load().unwrap().preferences, Preferences::default());
        let imports = store.imports();
        fs::create_dir(&imports).unwrap();
        let asset = |name: &str, title: &str| {
            let path = imports.join(name);
            fs::write(&path, name).unwrap();
            Source {
                path: Some(path),
                original_path: Some(root.join(title)),
                codec: "H264".into(),
                ..Source::demo()
            }
        };
        let front = asset("1-1.media", "Верхний 🎬.mp4");
        let glow = asset("1-2.media", "Свечение.mp4");
        let replaced = asset("1-3.media", "Старое видео.mp4");
        let mut session = Session::default();
        session.editor.scene = Scene { front: front.clone(), glow: Some(glow.clone()) };
        session.editor.layers = Layers { preset: GlyphPreset::Math,
            shape: GlowShape::Glyphs(GlyphPreset::Braille), resolution: Resolution::Custom(1440, 1080),
            columns: 350, glow_opacity: 25, crop_custom: false, ..Layers::default() };
        session.wallpaper = Some(session.editor.clone());
        session.lane = Lane::Glow;
        session.scope = ExportScope::Glow;
        session.format = Format::Gif;
        session.original = true;
        session.colors[6] = 12345;
        session.preferences = Preferences {
            show_editor_on_login: true,
            restore_wallpaper: false,
            pause_fullscreen: false,
            close_behavior: CloseBehavior::AlwaysTray,
        };
        store.save(&session).unwrap();
        session.editor.scene.glow = None;
        session.editor.layers.top_opacity = 62;
        store.save(&session).unwrap();
        drop(store);

        let store = Store::open(root.clone()).unwrap();
        let restored = store.load().unwrap();
        assert_eq!(restored.editor.scene.front.title(), "Верхний 🎬.mp4");
        assert_eq!(restored.editor.scene.front.path, front.path);
        assert!(restored.editor.scene.glow.is_none());
        assert_eq!(restored.editor.layers, session.editor.layers);
        assert_eq!(restored.editor.scene.front.output_size(restored.editor.layers.resolution, 1440), (1440, 1080));
        assert_eq!(restored.editor.scene.front.output_size(restored.editor.layers.resolution, 1280), (1280, 960));
        let wallpaper = restored.wallpaper.as_ref().unwrap();
        assert_eq!(wallpaper.scene.glow.as_ref().unwrap().path, glow.path);
        assert_eq!(wallpaper.layers, session.wallpaper.as_ref().unwrap().layers);
        assert!(restored.lane == Lane::Glow && restored.scope == ExportScope::Glow);
        assert!(restored.format == Format::Gif && restored.original && restored.colors[6] == 12345);
        assert_eq!(restored.preferences, session.preferences);

        let state = root.join(STATE_NAME);
        let previous = fs::read_to_string(&state).unwrap().lines()
            .filter(|line| !line.starts_with("app.")).collect::<Vec<_>>().join("\n");
        fs::write(&state, previous).unwrap();
        assert_eq!(store.load().unwrap().preferences, Preferences::default());

        store.prune_imports(&restored);
        assert!(!replaced.path.unwrap().exists());
        assert!(glow.path.as_ref().unwrap().exists());
        let mut stopped = restored;
        stopped.wallpaper = None;
        store.save(&stopped).unwrap();
        store.prune_imports(&stopped);
        assert!(store.load().unwrap().wallpaper.is_none());
        assert!(!glow.path.unwrap().exists());
        fs::remove_file(front.path.unwrap()).unwrap();
        drop(store);
        fs::remove_dir(imports).unwrap();
        fs::remove_file(root.join(STATE_NAME)).unwrap();
        fs::remove_file(root.join("session.lock")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
