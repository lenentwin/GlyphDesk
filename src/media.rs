use crate::engine::{DEMO_DURATION, Frame, Layers, Renderer, Resolution, TopLayer, demo_frame};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, String>;
const SAMPLE_EDGE: usize = 1280;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn TerminateProcess(process: isize, exit_code: u32) -> i32;
}

#[derive(Clone, Default)]
pub struct Cancel(Arc<Cancellation>);

#[derive(Default)]
struct Cancellation {
    flag: AtomicBool,
    handles: Mutex<Vec<usize>>,
}

impl Cancel {
    pub fn stop(&self) {
        self.0.flag.store(true, Ordering::Relaxed);
        for &handle in self.0.handles.lock().unwrap().iter() {
            // Each handle belongs to a Child held by Process until it unregisters.
            unsafe { TerminateProcess(handle as isize, 1223) };
        }
    }

    pub fn check(&self) -> Result<()> {
        if self.0.flag.load(Ordering::Relaxed) {
            return Err("Операция отменена.".into());
        }
        Ok(())
    }
}

struct Process {
    child: Child,
    cancel: Cancel,
    log: Option<JoinHandle<String>>,
}

impl Process {
    fn spawn(command: &mut Command, cancel: &Cancel) -> Result<Self> {
        cancel.check()?;
        let mut child = command
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Не удалось запустить обработчик медиа. {error}"))?;
        {
            let mut handles = cancel.0.handles.lock().unwrap();
            handles.push(child.as_raw_handle() as usize);
        }
        let log = child.stderr.take().map(|stderr| thread::spawn(move || read_log(stderr)));
        let process = Self { child, cancel: cancel.clone(), log };
        cancel.check()?;
        Ok(process)
    }

    fn finish(&mut self) -> Result<()> {
        let status = self.child.wait().map_err(|error| error.to_string())?;
        self.cancel.check()?;
        if status.success() {
            if let Some(log) = self.log.take() {
                let _ = log.join();
            }
            return Ok(());
        }
        Err(self.error(status))
    }

    fn error(&mut self, status: ExitStatus) -> String {
        let detail = self.log.take().and_then(|thread| thread.join().ok()).unwrap_or_default();
        let line = detail.lines().take(4).collect::<Vec<_>>().join("\n");
        if line.trim().is_empty() {
            format!("FFmpeg завершился с кодом {status}.")
        } else {
            line
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let handle = self.child.as_raw_handle() as usize;
        self.cancel.0.handles.lock().unwrap().retain(|&id| id != handle);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_log(mut stderr: ChildStderr) -> String {
    let mut report = Vec::new();
    let mut bytes = [0u8; 4096];
    while let Ok(count) = stderr.read(&mut bytes) {
        if count == 0 {
            break;
        }
        let remaining = 8192usize.saturating_sub(report.len());
        report.extend_from_slice(&bytes[..count.min(remaining)]);
    }
    String::from_utf8_lossy(&report).into_owned()
}

#[derive(Clone)]
pub struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Tools {
    pub fn find() -> Result<Self> {
        let mut folders = Vec::new();
        if let Some(dir) = std::env::var_os("GLYPH_DESK_MEDIA") {
            folders.push(PathBuf::from(dir));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                folders.push(dir.join("media"));
                folders.push(dir.to_path_buf());
            }
        }
        if let Some(path) = std::env::var_os("PATH") {
            folders.extend(std::env::split_paths(&path));
        }
        for folder in folders.into_iter().filter(|dir| dir.is_absolute()) {
            let ffmpeg = folder.join("ffmpeg.exe");
            let ffprobe = folder.join("ffprobe.exe");
            if ffmpeg.is_file() && ffprobe.is_file() {
                return Ok(Self { ffmpeg, ffprobe });
            }
        }
        Err("FFmpeg не найден. Распакуйте папку media рядом с GlyphDesk.exe или добавьте FFmpeg и FFprobe в PATH.".into())
    }

    fn ffmpeg(&self) -> Command {
        let mut command = Command::new(&self.ffmpeg);
        command.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-filter_threads", "2",
            "-filter_complex_threads", "2"]);
        command
    }
}

#[derive(Clone)]
pub struct Source {
    pub path: Option<PathBuf>,
    pub original_path: Option<PathBuf>,
    pub width: usize,
    pub height: usize,
    pub ratio: f64,
    pub fps: f64,
    pub duration: Option<f64>,
    pub still: bool,
    pub codec: String,
}

impl Source {
    pub fn demo() -> Self {
        Self {
            path: None, original_path: None, width: 1280, height: 720, ratio: 16.0 / 9.0, fps: 24.0,
            duration: Some(DEMO_DURATION), still: false, codec: "ДЕМО".into(),
        }
    }

    pub fn display_path(&self) -> Option<&Path> {
        self.original_path.as_deref().or(self.path.as_deref())
    }

    pub fn title(&self) -> String {
        self.display_path().and_then(Path::file_name).map_or_else(
            || "Кольца Сатурна".into(), |name| name.to_string_lossy().into_owned(),
        )
    }

    pub fn size(&self, max_edge: usize) -> (usize, usize) {
        let long = self.width.max(self.height).clamp(max_edge.min(320), max_edge);
        self.render_size(long)
    }

    pub fn render_size(&self, long: usize) -> (usize, usize) {
        let (width, height) = if self.ratio >= 1.0 {
            (long, (long as f64 / self.ratio).round() as usize)
        } else {
            ((long as f64 * self.ratio).round() as usize, long)
        };
        ((width.max(2) + 1) & !1, (height.max(2) + 1) & !1)
    }

    pub fn output_size(&self, resolution: Resolution, max_edge: usize) -> (usize, usize) {
        match resolution {
            Resolution::Custom(width, height) => {
                let edge = resolution.edge();
                let scale = |side| (usize::from(side) * max_edge.min(edge) / edge).max(1);
                (scale(width), scale(height))
            }
            _ => self.render_size(max_edge),
        }
    }

    pub fn playback_fps(&self) -> f64 {
        self.fps.clamp(5.0, 30.0)
    }

    pub fn is_input(&self, path: &Path) -> bool {
        self.path.iter().chain(&self.original_path).any(|input| same_file(input, path))
    }
}

#[derive(Clone)]
pub struct Scene {
    pub front: Source,
    pub glow: Option<Source>,
}

impl Scene {
    pub fn clock(&self) -> &Source {
        timeline(&self.front, self.glow.as_ref())
    }

    pub fn sources(&self) -> impl Iterator<Item = &Source> {
        std::iter::once(&self.front).chain(self.glow.as_ref())
    }
}

pub fn timeline<'a>(front: &'a Source, glow: Option<&'a Source>) -> &'a Source {
    glow.filter(|source| front.still && !source.still).unwrap_or(front)
}

#[derive(Clone)]
pub struct Frames {
    pub front: Arc<Frame>,
    pub glow: Option<Arc<Frame>>,
}

pub fn probe(path: PathBuf, tools: &Tools, cancel: &Cancel) -> Result<Source> {
    if !path.is_file() {
        return Err("Выберите один файл с изображением или видео.".into());
    }
    let mut command = Command::new(&tools.ffprobe);
    command
        .args(["-v", "error", "-protocol_whitelist", "fd", "-select_streams", "V:0",
            "-show_entries", "stream=codec_name,width,height,sample_aspect_ratio,avg_frame_rate,r_frame_rate,nb_frames,duration:stream_side_data=rotation:format=format_name,duration",
            "-of", "default", "-i", "fd:"])
        .stdin(input_file(&path)?)
        .stdout(Stdio::piped());
    let mut process = Process::spawn(&mut command, cancel)?;
    let mut output = String::new();
    process.child.stdout.take().unwrap().read_to_string(&mut output).map_err(|e| e.to_string())?;
    process.finish()?;
    let field = |name: &str| {
        output.lines().filter_map(|line| line.split_once('=')).find_map(|(key, value)| {
            (key == name && value != "N/A").then_some(value)
        })
    };
    let size = |axis| field(axis).and_then(|value| value.parse::<usize>().ok()).filter(|&n| n > 0);
    let (Some(mut width), Some(mut height)) = (size("width"), size("height")) else {
        return Err("В файле нет видеодорожки или изображения.".into());
    };
    let codec = field("codec_name").unwrap_or("video");
    let container = field("format_name").unwrap_or("");
    let mut ratio = width as f64 / height as f64
        * field("sample_aspect_ratio").and_then(parse_rate).unwrap_or(1.0);
    if field("rotation").and_then(|angle| angle.parse::<i32>().ok())
        .is_some_and(|angle| angle.rem_euclid(180) == 90)
    {
        std::mem::swap(&mut width, &mut height);
        ratio = 1.0 / ratio;
    }
    let fps = field("avg_frame_rate").and_then(parse_rate)
        .or_else(|| field("r_frame_rate").and_then(parse_rate)).unwrap_or(24.0);
    let duration = field("duration").and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0);
    let image_extension = path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "heic" | "heif" | "avif"));
    let still = (container.ends_with("_pipe") || container == "image2" || container == "ico")
        && codec != "apng"
        || field("nb_frames") == Some("1") && (matches!(codec, "gif" | "apng") || image_extension);
    Ok(Source {
        path: Some(path), original_path: None, width, height, ratio, fps, duration: if still { None } else { duration },
        still, codec: codec.to_uppercase(),
    })
}

fn parse_rate(input: &str) -> Option<f64> {
    let (numerator, denominator) = input.split_once(['/', ':'])?;
    let result = numerator.parse::<f64>().ok()? / denominator.parse::<f64>().ok()?;
    (result.is_finite() && result > 0.0).then_some(result)
}

fn input_file(path: &Path) -> Result<Stdio> {
    // The inherited file stays seekable and keeps the user's path in the native Unicode API.
    File::open(path).map(Stdio::from).map_err(|error| format!("Не удалось открыть файл. {error}"))
}

enum StreamKind {
    Synthetic { end: u64 },
    File { process: Process, pipe: std::process::ChildStdout },
}

struct Stream {
    width: usize,
    height: usize,
    kind: StreamKind,
    index: u64,
    start: f64,
    fps: f64,
    cancel: Cancel,
}

impl Stream {
    fn open(source: &Source, tools: Option<&Tools>, max_edge: usize, fps: f64, start: f64,
        single: bool, cancel: &Cancel) -> Result<Self>
    {
        cancel.check()?;
        let (width, height) = source.size(max_edge);
        let kind = if let Some(path) = source.path.as_ref() {
            let mut command = tools.ok_or_else(|| "FFmpeg не найден.".to_owned())?.ffmpeg();
            command.args(["-protocol_whitelist", "fd", "-fflags", "+genpts", "-threads", "4"]);
            let seek = start > 0.001 && !source.still;
            if seek && source.duration.is_some() {
                command.args(["-ss", &format!("{start:.6}")]);
            }
            command.args(["-i", "fd:"]);
            if seek && source.duration.is_none() {
                command.args(["-ss", &format!("{start:.6}")]);
            }
            let mut filter = format!("scale={width}:{height}:flags=area,setsar=1");
            if !single && !source.still {
                filter = format!("fps={fps:.6},{}", filter);
            }
            command.args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf", &filter]);
            if single || source.still {
                command.args(["-frames:v", "1"]);
            }
            command.args(["-pix_fmt", "bgra", "-c:v", "rawvideo", "-threads:v", "1",
                    "-f", "rawvideo", "pipe:1"])
                .stdin(input_file(path)?).stdout(Stdio::piped());
            let mut process = Process::spawn(&mut command, cancel)?;
            let pipe = process.child.stdout.take().unwrap();
            StreamKind::File { process, pipe }
        } else {
            let end = if single { 1 } else { ((DEMO_DURATION - start).max(0.0) * fps).ceil() as u64 };
            StreamKind::Synthetic { end }
        };
        Ok(Self { width, height, kind, index: 0, start, fps, cancel: cancel.clone() })
    }

    fn next(&mut self) -> Result<Option<Frame>> {
        self.cancel.check()?;
        let frame = match &mut self.kind {
            StreamKind::Synthetic { end } => {
                if self.index >= *end {
                    return Ok(None);
                }
                demo_frame(self.width, self.height, self.start + self.index as f64 / self.fps)
            }
            StreamKind::File { process, pipe } => {
                let mut frame = Frame::blank(self.width, self.height);
                let buffer = frame.bytes_mut();
                match pipe.read(buffer) {
                    Ok(0) => {
                        process.finish()?;
                        return Ok(None);
                    }
                    Ok(count) => {
                        if let Err(error) = pipe.read_exact(&mut buffer[count..]) {
                            process.finish()?;
                            return Err(format!("Не удалось прочитать кадр. {error}"));
                        }
                    }
                    Err(error) => return Err(format!("Не удалось прочитать кадр. {error}")),
                }
                frame
            }
        };
        self.index += 1;
        Ok(Some(frame))
    }
}

struct TrackReader<'a> {
    source: &'a Source,
    tools: Option<&'a Tools>,
    max_edge: usize,
    fps: f64,
    cancel: &'a Cancel,
    stream: Stream,
    still: Option<Arc<Frame>>,
    repeat: bool,
}

impl<'a> TrackReader<'a> {
    fn open(source: &'a Source, tools: Option<&'a Tools>, max_edge: usize, fps: f64,
        seconds: f64, single: bool, repeat: bool, cancel: &'a Cancel) -> Result<Self>
    {
        let stream = Stream::open(source, tools, max_edge, fps, seconds, single, cancel)?;
        Ok(Self { source, tools, max_edge, fps, cancel, stream, still: None, repeat })
    }

    fn next(&mut self) -> Result<Option<Arc<Frame>>> {
        if let Some(still) = &self.still { return Ok(Some(still.clone())); }
        let mut frame = self.stream.next()?;
        if frame.is_none() && self.repeat {
            self.stream = Stream::open(self.source, self.tools, self.max_edge, self.fps, 0.0, false, self.cancel)?;
            frame = self.stream.next()?;
        }
        let frame = frame.map(Arc::new);
        if self.source.still { self.still = frame.clone(); }
        Ok(frame)
    }
}

struct SceneReader<'a> {
    front: TrackReader<'a>,
    glow: Option<TrackReader<'a>>,
    glow_clock: bool,
    single: bool,
    yielded: bool,
}

impl<'a> SceneReader<'a> {
    fn open(scene: &'a Scene, tools: Option<&'a Tools>, edges: [usize; 2], fps: f64,
        seconds: f64, single: bool, cancel: &'a Cancel) -> Result<Self>
    {
        let glow_clock = scene.front.still && scene.glow.as_ref().is_some_and(|glow| !glow.still);
        let front = TrackReader::open(&scene.front, tools, edges[0], fps, seconds, single, false, cancel)?;
        let glow = scene.glow.as_ref().map(|glow| {
            let start = if glow_clock { seconds }
                else { glow.duration.map_or(0.0, |duration| seconds % duration) };
            TrackReader::open(glow, tools, edges[1], fps, start, single, !glow_clock && !single, cancel)
        }).transpose()?;
        Ok(Self { front, glow, glow_clock, single: single || scene.clock().still, yielded: false })
    }

    fn next(&mut self) -> Result<Option<Frames>> {
        if self.single && self.yielded { return Ok(None); }
        let (front, glow) = if self.glow_clock {
            let Some(glow) = self.glow.as_mut().unwrap().next()? else { return Ok(None); };
            (self.front.next()?, Some(glow))
        } else {
            let Some(front) = self.front.next()? else { return Ok(None); };
            let glow = match self.glow.as_mut() {
                Some(glow) => Some(glow.next()?.ok_or_else(|| "Во втором источнике нет кадров.".to_owned())?),
                None => None,
            };
            (Some(front), glow)
        };
        let front = front.ok_or_else(|| "В верхнем источнике нет кадров.".to_owned())?;
        self.yielded = true;
        Ok(Some(Frames { front, glow }))
    }

}

fn sampling_edges(edge: usize, layers: Layers) -> [usize; 2] {
    let sample_edge = edge.min(SAMPLE_EDGE);
    let front = if layers.top == TopLayer::Video && layers.top_opacity > 0 { edge } else { sample_edge };
    [front, sample_edge]
}

pub enum PlaybackEvent {
    Frame(f64, Frames),
    End,
    Error(String),
}

pub struct Playback {
    pub events: Receiver<PlaybackEvent>,
    cancel: Cancel,
}

impl Playback {
    pub fn start(scene: Scene, tools: Option<Tools>, max_edge: usize, seconds: f64,
        layers: Option<Layers>) -> Self
    {
        let (tx, events) = mpsc::sync_channel(if layers.is_some() { 1 } else { 2 });
        let cancel = Cancel::default();
        let signal = cancel.clone();
        thread::spawn(move || {
            let run = || -> Result<()> {
                let fps = scene.clock().playback_fps();
                let edges = layers.map_or([max_edge; 2], |settings| sampling_edges(max_edge, settings));
                let size = layers.map_or_else(|| scene.front.render_size(max_edge),
                    |settings| scene.front.output_size(settings.resolution, max_edge));
                let mut stream = SceneReader::open(
                    &scene, tools.as_ref(), edges, fps, seconds, false, &signal,
                )?;
                let renderer = layers.map(|_| Renderer::new());
                let mut index = 0u64;
                while let Some(frames) = stream.next()? {
                    let frames = match (&renderer, layers) {
                        (Some(render), Some(settings)) => Frames {
                            front: Arc::new(render.compose(&frames.front, frames.glow.as_deref(), settings, size)),
                            glow: None,
                        },
                        _ => frames,
                    };
                    let time = seconds + index as f64 / fps;
                    if tx.send(PlaybackEvent::Frame(time, frames)).is_err() {
                        return Ok(());
                    }
                    index += 1;
                }
                if index == 0 {
                    return Err("В этой позиции нет кадра.".into());
                }
                let _ = tx.send(PlaybackEvent::End);
                Ok(())
            };
            if let Err(error) = run() {
                let _ = tx.send(PlaybackEvent::Error(error));
            }
        });
        Self { events, cancel }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.cancel.stop();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mp4,
    Gif,
    Png,
    Jpeg,
}

impl Format {
    pub const ALL: [Self; 4] = [Self::Mp4, Self::Gif, Self::Png, Self::Jpeg];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    pub fn animated(self) -> bool {
        matches!(self, Self::Mp4 | Self::Gif)
    }
}

pub struct Export<'a> {
    pub scene: &'a Scene,
    pub tools: &'a Tools,
    pub layers: Layers,
    pub format: Format,
    pub path: &'a Path,
    pub position: f64,
}

impl Export<'_> {
    pub fn run(self, cancel: &Cancel, mut report: impl FnMut(f64)) -> Result<()> {
        if self.scene.sources().any(|source| source.is_input(self.path))
        {
            return Err("Сохраните результат в другой файл, чтобы сохранить исходник.".into());
        }
        let source = self.scene.clock();
        let single = !self.format.animated() || source.still;
        let mut fps = source.playback_fps();
        let edge = self.layers.resolution.edge();
        let size = self.scene.front.output_size(self.layers.resolution, edge);
        let (width, height) = size;
        if self.format == Format::Mp4 && (width % 2 != 0 || height % 2 != 0) {
            return Err("Для MP4 ширина и высота должны быть чётными.".into());
        }
        if self.format == Format::Gif {
            fps = fps.min(20.0);
        }
        let start = if single { self.position } else { 0.0 };
        let edges = sampling_edges(edge, self.layers);
        let mut stream = SceneReader::open(self.scene, Some(self.tools), edges, fps, start, single, cancel)?;
        let temporary = Temporary::beside(self.path, self.format.extension())?;
        let mut encoder = self.tools.ffmpeg();
        encoder.args(["-y", "-f", "rawvideo", "-pixel_format", "bgra", "-video_size",
            &format!("{width}x{height}"), "-framerate", &format!("{fps:.6}"),
            "-i", "pipe:0"]);
        encoder.args(["-map", "0:v:0"]);
        match self.format {
            Format::Mp4 => {
                let name = h264_encoder(self.tools, cancel)?;
                encoder.args(["-c:v", name, "-pix_fmt", "yuv420p", "-threads:v", "4", "-movflags", "+faststart"]);
                match name {
                    "libx264" => encoder.args(["-preset", "fast", "-crf", "17"]),
                    "libopenh264" => {
                        let bitrate = match edge {
                            3840.. => "24M",
                            2560.. => "16M",
                            1920.. => "10M",
                            _ => "5M",
                        };
                        encoder.args(["-b:v", bitrate, "-g", "60"])
                    }
                    _ => encoder.args(["-q:v", "2"]),
                };
            }
            Format::Gif => {
                encoder.args(["-vf", "split[a][b];[a]palettegen=stats_mode=single[p];[b][p]paletteuse=new=1:dither=bayer:bayer_scale=4",
                    "-loop", "0"]);
            }
            Format::Png => { encoder.args(["-c:v", "png", "-frames:v", "1", "-f", "image2", "-update", "1"]); }
            Format::Jpeg => { encoder.args(["-c:v", "mjpeg", "-q:v", "2", "-frames:v", "1", "-f", "image2", "-update", "1"]); }
        }
        temporary.set_output(&mut encoder);
        encoder.stdin(Stdio::piped()).stdout(Stdio::null());
        let mut output = Process::spawn(&mut encoder, cancel)?;
        let mut pipe = BufWriter::new(output.child.stdin.take().unwrap());
        let renderer = Renderer::new();
        let mut frame_count = 0u64;
        while let Some(frames) = stream.next()? {
            let rendered = renderer.compose(&frames.front, frames.glow.as_deref(), self.layers, size);
            if let Err(error) = pipe.write_all(rendered.bytes()) {
                drop(pipe);
                output.finish()?;
                return Err(format!("Не удалось записать кадр. {error}"));
            }
            frame_count += 1;
            if frame_count == 1 || frame_count % 8 == 0 {
                report(frame_count as f64 / fps);
            }
        }
        drop(pipe);
        output.finish()?;
        if frame_count == 0 {
            return Err("Не удалось получить ни одного кадра.".into());
        }
        cancel.check()?;
        if self.format == Format::Mp4 && !single {
            if let Some(path) = source.path.as_deref() {
                let muxed = Temporary::beside(self.path, "mp4")?;
                let mut muxer = self.tools.ffmpeg();
                muxer.args(["-y", "-i"]).arg(temporary.file_name())
                    .args(["-protocol_whitelist", "fd", "-i", "fd:", "-map", "0:v:0",
                        "-map", "1:a:0?", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k",
                        "-af", "apad", "-shortest", "-movflags", "+faststart"])
                    .stdin(input_file(path)?).stdout(Stdio::null());
                muxed.set_output(&mut muxer);
                Process::spawn(&mut muxer, cancel)?.finish()?;
                cancel.check()?;
                return muxed.commit(self.path);
            }
        }
        temporary.commit(self.path)
    }
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => a == b,
    }
}

fn h264_encoder(tools: &Tools, cancel: &Cancel) -> Result<&'static str> {
    let mut command = Command::new(&tools.ffmpeg);
    command.args(["-hide_banner", "-encoders"]).stdin(Stdio::null()).stdout(Stdio::piped());
    let mut process = Process::spawn(&mut command, cancel)?;
    let mut output = String::new();
    process.child.stdout.take().unwrap().read_to_string(&mut output).map_err(|e| e.to_string())?;
    process.finish()?;
    Ok(["libx264", "libopenh264", "mpeg4"].into_iter().find(|candidate| {
        output.lines().any(|line| line.split_whitespace().nth(1) == Some(*candidate))
    }).unwrap_or("mpeg4"))
}

pub(crate) struct Temporary {
    pub(crate) path: PathBuf,
}

impl Temporary {
    pub(crate) fn beside(output: &Path, extension: &str) -> Result<Self> {
        let mut name = OsString::from(".glyphdesk-");
        name.push(unique_name());
        name.push(".");
        name.push(extension);
        let path = output.with_file_name(name);
        OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
        Ok(Self { path })
    }

    pub(crate) fn commit(self, output: &Path) -> Result<()> {
        fs::rename(&self.path, output).map_err(|error| format!("Не удалось сохранить файл. {error}"))
    }

    fn file_name(&self) -> &std::ffi::OsStr { self.path.file_name().unwrap() }

    fn set_output(&self, command: &mut Command) {
        command.current_dir(self.path.parent().unwrap_or_else(|| Path::new("."))).arg(self.file_name());
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn unique_name() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{}-{nanos}", std::process::id())
}

pub(crate) fn data_directory() -> Result<PathBuf> {
    let path = std::env::var_os("GLYPH_DESK_DATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("GlyphDesk").into_os_string()))
        .ok_or_else(|| "Не удалось определить папку данных Glyph Desk.".to_owned())?;
    std::path::absolute(path).map_err(|error| error.to_string())
}

pub fn create_wallpaper(scene: &Scene, tools: Option<&Tools>, layers: Layers, cancel: &Cancel) -> Result<PathBuf> {
    let edge = layers.resolution.edge();
    let frames = SceneReader::open(scene, tools, sampling_edges(edge, layers), 24.0, 0.0, true, cancel)?
        .next()?.ok_or_else(|| "Изображение не декодировано.".to_owned())?;
    let result = Renderer::new().compose(&frames.front, frames.glow.as_deref(), layers, scene.front.output_size(layers.resolution, edge));
    let data_dir = data_directory()?;
    fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let path = data_dir.join(format!("wallpaper-{}.bmp", unique_name()));
    let temporary = Temporary::beside(&path, "bmp")?;
    let mut output = BufWriter::new(File::create(&temporary.path).map_err(|e| e.to_string())?);
    write_bitmap(&mut output, &result).map_err(|e| e.to_string())?;
    output.flush().map_err(|e| e.to_string())?;
    drop(output);
    cancel.check()?;
    temporary.commit(&path)?;
    Ok(path)
}

fn write_bitmap(output: &mut impl Write, frame: &Frame) -> io::Result<()> {
    let size = frame.bytes().len() as u32;
    output.write_all(b"BM")?;
    output.write_all(&(54 + size).to_le_bytes())?;
    output.write_all(&[0; 4])?;
    output.write_all(&54u32.to_le_bytes())?;
    output.write_all(&40u32.to_le_bytes())?;
    output.write_all(&(frame.width as i32).to_le_bytes())?;
    output.write_all(&(-(frame.height as i32)).to_le_bytes())?;
    output.write_all(&1u16.to_le_bytes())?;
    output.write_all(&32u16.to_le_bytes())?;
    output.write_all(&[0; 4])?;
    output.write_all(&size.to_le_bytes())?;
    output.write_all(&[0; 16])?;
    output.write_all(frame.bytes())
}
