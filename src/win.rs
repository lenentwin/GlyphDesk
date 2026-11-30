#![allow(non_snake_case, clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

pub type HWND = isize;
pub type HDC = isize;
pub type HANDLE = isize;
pub type LRESULT = isize;
pub type WndProc = unsafe extern "system" fn(HWND, u32, usize, isize) -> LRESULT;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { left: x, top: y, right: x + width, bottom: y + height }
    }

    pub fn width(self) -> i32 { self.right - self.left }
    pub fn height(self) -> i32 { self.bottom - self.top }

    pub fn contains(self, point: Point) -> bool {
        (self.left..self.right).contains(&point.x) && (self.top..self.bottom).contains(&point.y)
    }
}

#[repr(C)]
pub struct WndClass {
    pub size: u32,
    pub style: u32,
    pub callback: Option<WndProc>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: HANDLE,
    pub icon: HANDLE,
    pub cursor: HANDLE,
    pub background: HANDLE,
    pub menu_name: *const u16,
    pub class_name: *const u16,
    pub icon_small: HANDLE,
}

#[repr(C)]
#[derive(Default)]
pub struct Message {
    pub window: HWND,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub point: Point,
    pub private: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Paint {
    pub dc: HDC,
    pub erase: i32,
    pub rect: Rect,
    pub restore: i32,
    pub update: i32,
    pub reserved: [u8; 32],
}

#[repr(C)]
pub struct MinMax {
    pub reserved: Point,
    pub maximum_size: Point,
    pub maximum_position: Point,
    pub minimum_track_size: Point,
    pub maximum_track_size: Point,
}

#[repr(C)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    pub work: Rect,
    pub flags: u32,
}

#[repr(C)]
pub struct BitmapInfo {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bit_count: u16,
    pub compression: u32,
    pub size_image: u32,
    pub x_density: i32,
    pub y_density: i32,
    pub colors_used: u32,
    pub colors_important: u32,
}

impl BitmapInfo {
    pub fn bgra(width: usize, height: usize) -> Self {
        Self {
            size: 40, width: width as i32, height: -(height as i32), planes: 1,
            bit_count: 32, compression: 0, size_image: 0, x_density: 0, y_density: 0,
            colors_used: 0, colors_important: 0,
        }
    }
}

#[repr(C)]
struct FileDialog {
    size: u32,
    owner: HWND,
    instance: HANDLE,
    filter: *const u16,
    custom_filter: *mut u16,
    max_custom_filter: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_file_title: u32,
    initial_dir: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    file_extension: u16,
    default_ext: *const u16,
    custom_data: isize,
    hook: HANDLE,
    template: *const u16,
    reserved_ptr: *mut c_void,
    reserved: u32,
    flags_ex: u32,
}

#[repr(C)]
struct ColorDialog {
    size: u32,
    owner: HWND,
    instance: HANDLE,
    color: u32,
    custom_colors: *mut u32,
    flags: u32,
    custom_data: isize,
    hook: HANDLE,
    template: *const u16,
}

#[repr(C)]
pub struct TrayData {
    pub size: u32,
    pub window: HWND,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub icon: HANDLE,
    pub tip: [u16; 128],
    pub state: u32,
    pub state_mask: u32,
    pub info: [u16; 256],
    pub version_or_timeout: u32,
    pub info_title: [u16; 64],
    pub info_flags: u32,
    pub guid: [u8; 16],
    pub balloon: HANDLE,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassExW(class: *const WndClass) -> u16;
    pub fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32,
        x: i32, y: i32, width: i32, height: i32, parent: HWND, menu: HANDLE,
        instance: HANDLE, parameter: *mut c_void) -> HWND;
    pub fn DefWindowProcW(window: HWND, msg: u32, wparam: usize, lparam: isize) -> LRESULT;
    pub fn ShowWindow(window: HWND, command: i32) -> i32;
    pub fn UpdateWindow(window: HWND) -> i32;
    pub fn DestroyWindow(window: HWND) -> i32;
    pub fn IsWindow(window: HWND) -> i32;
    pub fn IsWindowVisible(window: HWND) -> i32;
    pub fn IsIconic(window: HWND) -> i32;
    pub fn SetForegroundWindow(window: HWND) -> i32;
    pub fn GetForegroundWindow() -> HWND;
    pub fn PostQuitMessage(code: i32);
    pub fn PostMessageW(window: HWND, msg: u32, wparam: usize, lparam: isize) -> i32;
    pub fn RegisterWindowMessageW(message: *const u16) -> u32;
    pub fn GetMessageW(message: *mut Message, window: HWND, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> LRESULT;
    pub fn LoadIconW(instance: HANDLE, name: *const u16) -> HANDLE;
    pub fn LoadCursorW(instance: HANDLE, name: *const u16) -> HANDLE;
    pub fn SetCursor(cursor: HANDLE) -> HANDLE;
    pub fn SetTimer(window: HWND, id: usize, interval: u32, callback: HANDLE) -> usize;
    pub fn KillTimer(window: HWND, id: usize) -> i32;
    pub fn GetClientRect(window: HWND, rect: *mut Rect) -> i32;
    pub fn GetWindowRect(window: HWND, rect: *mut Rect) -> i32;
    pub fn GetCursorPos(point: *mut Point) -> i32;
    pub fn GetClassNameW(window: HWND, buffer: *mut u16, max_count: i32) -> i32;
    pub fn GetParent(window: HWND) -> HWND;
    pub fn SetParent(window: HWND, parent: HWND) -> HWND;
    pub fn ScreenToClient(window: HWND, point: *mut Point) -> i32;
    pub fn ClientToScreen(window: HWND, point: *mut Point) -> i32;
    pub fn InvalidateRect(window: HWND, rect: *const Rect, erase: i32) -> i32;
    pub fn BeginPaint(window: HWND, paint: *mut Paint) -> HDC;
    pub fn EndPaint(window: HWND, paint: *const Paint) -> i32;
    pub fn FillRect(dc: HDC, rect: *const Rect, brush: HANDLE) -> i32;
    pub fn DrawTextW(dc: HDC, text: *const u16, size: i32, rect: *mut Rect, format: u32) -> i32;
    pub fn MessageBoxW(window: HWND, text: *const u16, title: *const u16, kind: u32) -> i32;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn SetCapture(window: HWND) -> HWND;
    pub fn ReleaseCapture() -> i32;
    pub fn TrackMouseEvent(event: *mut TrackMouse) -> i32;
    pub fn SetProcessDpiAwarenessContext(context: HANDLE) -> i32;
    pub fn SetThreadDpiAwarenessContext(context: HANDLE) -> HANDLE;
    pub fn GetWindowDpiAwarenessContext(window: HWND) -> HANDLE;
    pub fn GetDpiForWindow(window: HWND) -> u32;
    pub fn GetDpiForSystem() -> u32;
    pub fn MonitorFromPoint(point: Point, flags: u32) -> HANDLE;
    pub fn GetMonitorInfoW(monitor: HANDLE, info: *mut MonitorInfo) -> i32;
    pub fn FindWindowW(class: *const u16, title: *const u16) -> HWND;
    pub fn FindWindowExW(parent: HWND, after: HWND, class: *const u16, title: *const u16) -> HWND;
    pub fn EnumWindows(callback: Option<unsafe extern "system" fn(HWND, isize) -> i32>, param: isize) -> i32;
    pub fn GetWindowLongPtrW(window: HWND, index: i32) -> isize;
    pub fn SetWindowLongPtrW(window: HWND, index: i32, value: isize) -> isize;
    pub fn SetWindowPos(window: HWND, after: HWND, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    pub fn SetLayeredWindowAttributes(window: HWND, key: u32, alpha: u8, flags: u32) -> i32;
    pub fn SendMessageTimeoutW(window: HWND, msg: u32, wparam: usize, lparam: isize, flags: u32,
        timeout_ms: u32, result: *mut usize) -> LRESULT;
    pub fn SystemParametersInfoW(action: u32, parameter: u32, value: *mut c_void, flags: u32) -> i32;
    pub fn CreatePopupMenu() -> HANDLE;
    pub fn AppendMenuW(menu: HANDLE, flags: u32, id: usize, title: *const u16) -> i32;
    pub fn TrackPopupMenu(menu: HANDLE, flags: u32, x: i32, y: i32, reserved: i32, owner: HWND, rect: *const Rect) -> i32;
    pub fn DestroyMenu(menu: HANDLE) -> i32;
}

#[repr(C)]
pub struct TrackMouse {
    pub size: u32,
    pub flags: u32,
    pub window: HWND,
    pub hover_time: u32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateCompatibleDC(dc: HDC) -> HDC;
    pub fn CreateCompatibleBitmap(dc: HDC, width: i32, height: i32) -> HANDLE;
    pub fn SelectObject(dc: HDC, handle: HANDLE) -> HANDLE;
    pub fn DeleteObject(handle: HANDLE) -> i32;
    pub fn DeleteDC(dc: HDC) -> i32;
    pub fn CreateSolidBrush(color: u32) -> HANDLE;
    pub fn CreatePen(style: i32, width: i32, color: u32) -> HANDLE;
    pub fn GetStockObject(object: i32) -> HANDLE;
    pub fn RoundRect(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> i32;
    pub fn Ellipse(dc: HDC, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn MoveToEx(dc: HDC, x: i32, y: i32, point: *mut Point) -> i32;
    pub fn LineTo(dc: HDC, x: i32, y: i32) -> i32;
    pub fn BitBlt(dst: HDC, x: i32, y: i32, width: i32, height: i32, src: HDC, sx: i32, sy: i32, rop: u32) -> i32;
    pub fn SetStretchBltMode(dc: HDC, mode: i32) -> i32;
    pub fn StretchDIBits(dc: HDC, dst_x: i32, dst_y: i32, dst_w: i32, dst_h: i32,
        src_x: i32, src_y: i32, src_w: i32, src_h: i32, bits: *const c_void, info: *const BitmapInfo,
        usage: u32, rop: u32) -> i32;
    pub fn CreateFontW(height: i32, width: i32, escapement: i32, orientation: i32, weight: i32,
        italic: u32, underline: u32, strikeout: u32, charset: u32, out_precision: u32,
        clip_precision: u32, quality: u32, pitch_and_family: u32, face: *const u16) -> HANDLE;
    pub fn SetBkMode(dc: HDC, mode: i32) -> i32;
    pub fn SetTextColor(dc: HDC, color: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(module: *const u16) -> HANDLE;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub fn DwmSetWindowAttribute(window: HWND, attribute: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(dialog: *mut FileDialog) -> i32;
    fn GetSaveFileNameW(dialog: *mut FileDialog) -> i32;
    fn ChooseColorW(dialog: *mut ColorDialog) -> i32;
    fn CommDlgExtendedError() -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn DragAcceptFiles(window: HWND, allow: i32);
    fn DragQueryFileW(drop: HANDLE, index: u32, buffer: *mut u16, length: u32) -> u32;
    fn DragFinish(drop: HANDLE);
    pub fn Shell_NotifyIconW(message: u32, data: *mut TrayData) -> i32;
    fn ShellExecuteW(window: HWND, verb: *const u16, file: *const u16, parameters: *const u16,
        directory: *const u16, show: i32) -> isize;
}

pub fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain([0]).collect() }

#[link(name = "user32")]
unsafe extern "system" {
    fn DialogBoxParamW(instance: HANDLE, template: *const u16, owner: HWND,
        proc: Option<WndProc>, parameter: isize) -> isize;
    fn EndDialog(window: HWND, result: isize) -> i32;
    fn SetDlgItemInt(window: HWND, id: i32, value: u32, signed: i32) -> i32;
    fn GetDlgItemInt(window: HWND, id: i32, valid: *mut i32, signed: i32) -> u32;
    fn CheckDlgButton(window: HWND, id: i32, check: u32) -> i32;
    fn IsDlgButtonChecked(window: HWND, id: i32) -> u32;
}

pub fn choose_resolution(owner: HWND, initial: (usize, usize), crop: bool)
    -> Result<Option<(crate::engine::Resolution, bool)>, String>
{
    let mut entry = ResolutionEntry { initial, crop, selected: None };
    let result = unsafe {
        DialogBoxParamW(GetModuleHandleW(std::ptr::null()), 102 as *const u16, owner,
            Some(resolution_dialog), (&mut entry as *mut ResolutionEntry) as isize)
    };
    if result == -1 { Err(std::io::Error::last_os_error().to_string()) } else { Ok(entry.selected) }
}

struct ResolutionEntry {
    initial: (usize, usize),
    crop: bool,
    selected: Option<(crate::engine::Resolution, bool)>,
}

unsafe extern "system" fn resolution_dialog(window: HWND, event: u32, wparam: usize, lparam: isize) -> isize {
    const ENTRY_POINTER: i32 = 16; // DWLP_USER on x64
    const WIDTH: i32 = 1001;
    const HEIGHT: i32 = 1002;
    const CROP: i32 = 1003;
    match (event, wparam as u16) {
        (0x0110, _) => unsafe { // WM_INITDIALOG
            let entry = &*(lparam as *const ResolutionEntry);
            SetWindowLongPtrW(window, ENTRY_POINTER, lparam);
            SetDlgItemInt(window, WIDTH, entry.initial.0 as u32, 0);
            SetDlgItemInt(window, HEIGHT, entry.initial.1 as u32, 0);
            CheckDlgButton(window, CROP, u32::from(entry.crop));
            1
        },
        (0x0111, 1) => unsafe { // WM_COMMAND / IDOK
            let dimension = |id| {
                let mut valid = 0;
                let value = GetDlgItemInt(window, id, &mut valid, 0);
                (valid != 0).then(|| u16::try_from(value).ok()).flatten()
            };
            if let Some(resolution) = dimension(WIDTH).zip(dimension(HEIGHT))
                .and_then(|(width, height)| crate::engine::Resolution::custom(width, height))
            {
                let entry = &mut *(GetWindowLongPtrW(window, ENTRY_POINTER) as *mut ResolutionEntry);
                entry.selected = Some((resolution, IsDlgButtonChecked(window, CROP) == 1));
                EndDialog(window, 1);
            } else {
                message(window, "Своё разрешение", "Введи ширину и высоту от 2 до 4096 пикселей.", 0x30);
            }
            1
        },
        (0x0111, 2) | (0x0010, _) => {
            unsafe { EndDialog(window, 0); }
            1
        }
        _ => 0,
    }
}

pub fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

pub fn open_shell(window: HWND, target: &Path) -> Result<(), String> {
    let target = wide_path(target);
    let code = unsafe {
        ShellExecuteW(window, wide("open").as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), 1)
    };
    if code > 32 { Ok(()) } else { Err(format!("Не удалось открыть в Windows (код {code}).")) }
}

pub fn lowest_point(value: isize) -> Point {
    Point { x: (value as u16 as i16).into(), y: ((value >> 16) as u16 as i16).into() }
}

pub fn message(window: HWND, title: &str, text: &str, kind: u32) {
    unsafe { MessageBoxW(window, wide(text).as_ptr(), wide(title).as_ptr(), kind) };
}

pub fn register_window(class_name: &str, procedure: WndProc) -> u16 {
    let name = wide(class_name);
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class = WndClass {
        size: std::mem::size_of::<WndClass>() as u32,
        style: 0,
        callback: Some(procedure),
        class_extra: 0, window_extra: 0,
        instance,
        icon: app_icon(),
        icon_small: app_icon(),
        cursor: unsafe { LoadCursorW(0, 32512 as *const u16) },
        background: 0,
        menu_name: std::ptr::null(),
        class_name: name.as_ptr(),
    };
    unsafe { RegisterClassExW(&class) }
}

pub fn app_icon() -> HANDLE {
    unsafe {
        let own = LoadIconW(GetModuleHandleW(std::ptr::null()), 101 as *const u16);
        if own == 0 { LoadIconW(0, 32512 as *const u16) } else { own }
    }
}

pub fn primary_monitor() -> MonitorInfo {
    let point = Point::default();
    let mut info = MonitorInfo {
        size: std::mem::size_of::<MonitorInfo>() as u32,
        monitor: Rect::new(0, 0, 1920, 1080),
        work: Rect::new(0, 0, 1920, 1040),
        flags: 0,
    };
    unsafe { GetMonitorInfoW(MonitorFromPoint(point, 1), &mut info) };
    info
}

pub fn choose_file(owner: HWND, export: Option<(&str, &str)>) -> std::result::Result<Option<PathBuf>, String> {
    let mut name = vec![0u16; 32_768];
    let mut dialog: FileDialog = unsafe { std::mem::zeroed() };
    dialog.size = std::mem::size_of::<FileDialog>() as u32;
    dialog.owner = owner;
    dialog.file = name.as_mut_ptr();
    dialog.max_file = name.len() as u32;
    dialog.filter_index = 1;
    let success;
    if let Some((suggested, ext)) = export {
        let title = wide("Сохранить результат");
        let extension = wide(ext);
        let filter = wide(&format!("{} (*.{ext})\0*.{ext}\0", ext.to_uppercase()));
        let suggested: Vec<_> = suggested.encode_utf16().take(240).collect();
        name[..suggested.len()].copy_from_slice(&suggested);
        dialog.title = title.as_ptr();
        dialog.filter = filter.as_ptr();
        dialog.default_ext = extension.as_ptr();
        dialog.flags = 0x80000 | 0x800 | 8 | 2;
        success = unsafe { GetSaveFileNameW(&mut dialog) != 0 };
    } else {
        let title = wide("Открыть видео или изображение");
        let filter = wide("Видео и изображения\0*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.avi;*.wmv;*.flv;*.mpeg;*.mpg;*.ts;*.m2ts;*.h264;*.264;*.h265;*.265;*.hevc;*.gif;*.png;*.apng;*.jpg;*.jpeg;*.webp;*.avif;*.bmp;*.tif;*.tiff;*.heic\0Все файлы\0*.*\0");
        dialog.title = title.as_ptr();
        dialog.filter = filter.as_ptr();
        dialog.flags = 0x80000 | 0x1000 | 0x800 | 8 | 4;
        success = unsafe { GetOpenFileNameW(&mut dialog) != 0 };
    }
    if !success {
        let result = unsafe { CommDlgExtendedError() };
        return if result == 0 { Ok(None) } else { Err(format!("Ошибка выбора файла ({result:#x}).")) };
    }
    let end = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
    Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(&name[..end]))))
}

pub fn dropped_file(drop: HANDLE) -> Option<PathBuf> {
    let length = unsafe { DragQueryFileW(drop, 0, std::ptr::null_mut(), 0) };
    let mut buffer = vec![0; length as usize + 1];
    let read = unsafe { DragQueryFileW(drop, 0, buffer.as_mut_ptr(), length + 1) };
    unsafe { DragFinish(drop) };
    (read > 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..read as usize])))
}

pub fn choose_color(owner: HWND, value: u32, favorites: &mut [u32; 16])
    -> std::result::Result<Option<u32>, String>
{
    let swap = |rgb: u32| ((rgb >> 16) & 255) | (rgb & 0x0000ff00) | ((rgb & 255) << 16);
    let mut color: ColorDialog = unsafe { std::mem::zeroed() };
    color.size = std::mem::size_of::<ColorDialog>() as u32;
    color.owner = owner;
    color.color = swap(value);
    color.custom_colors = favorites.as_mut_ptr();
    color.flags = 3; // CC_RGBINIT | CC_FULLOPEN
    if unsafe { ChooseColorW(&mut color) } != 0 {
        return Ok(Some(0xff000000 | swap(color.color)));
    }
    let result = unsafe { CommDlgExtendedError() };
    if result == 0 { Ok(None) } else { Err(format!("Не удалось открыть палитру ({result:#x}).")) }
}

pub fn popup_choice(owner: HWND, anchor: Option<Rect>, items: &[(&str, bool)]) -> Option<usize> {
    let menu = unsafe { CreatePopupMenu() };
    if menu == 0 { return None; }
    for (index, (label, selected)) in items.iter().enumerate() {
        unsafe { AppendMenuW(menu, if *selected { 8 } else { 0 }, index + 1, wide(label).as_ptr()); }
    }
    let mut point = anchor.map_or_else(Point::default, |rect| Point { x: rect.left, y: rect.bottom + 2 });
    let selection = unsafe {
        if anchor.is_some() { ClientToScreen(owner, &mut point); }
        else { GetCursorPos(&mut point); }
        let selection = TrackPopupMenu(menu, 0x0102, point.x, point.y, 0, owner, std::ptr::null());
        DestroyMenu(menu);
        selection
    };
    (selection > 0).then(|| selection as usize - 1)
}
