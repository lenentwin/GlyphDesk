use crate::engine::Frame;
use crate::win::*;
use std::cell::RefCell;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Arc;

const CLASS: &str = "GlyphDesk.Wallpaper";
const BLACK: u32 = 0x000d0907;
const COPY: u32 = 0x00cc0020;
pub const TRAY_MESSAGE: u32 = 0x8001;

thread_local! {
    static FRAME: RefCell<Option<Arc<Frame>>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
struct DesktopLayer {
    parent: HWND,
    insert_after: HWND,
    layered: bool,
}

pub struct Overlay {
    window: HWND,
    layer: DesktopLayer,
}

impl Overlay {
    pub fn new() -> Result<Self, String> {
        let layer = desktop_layer()?;
        register_window(CLASS, wallpaper_proc);
        let name = wide(CLASS);
        let bounds = primary_monitor().monitor;
        let title = wide("Glyph Desk — живые обои");
        let window = unsafe {
            let awareness = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(layer.parent));
            let mut origin = Point { x: bounds.left, y: bounds.top };
            ScreenToClient(layer.parent, &mut origin);
            let ex = 0x08000000 | 0x00000080 | 0x00000020 | if layer.layered { 0x00080000 } else { 0 };
            let mut window = CreateWindowExW(ex, name.as_ptr(), title.as_ptr(), 0x40000000,
                origin.x, origin.y, bounds.width(), bounds.height(),
                layer.parent, 0, GetModuleHandleW(null()), null_mut());
            if window == 0 {
                window = CreateWindowExW(ex, name.as_ptr(), title.as_ptr(), 0x80000000,
                    origin.x, origin.y, bounds.width(), bounds.height(),
                    0, 0, GetModuleHandleW(null()), null_mut());
                if window != 0 {
                    SetWindowLongPtrW(window, -16, 0x40000000);
                    SetParent(window, layer.parent);
                }
            }
            if awareness != 0 {
                SetThreadDpiAwarenessContext(awareness);
            }
            window
        };
        if window == 0 {
            return Err(format!("Не удалось создать окно обоев. {}", std::io::Error::last_os_error()));
        }
        if unsafe { GetParent(window) != layer.parent } {
            unsafe { DestroyWindow(window); }
            return Err("Проводник не разрешил добавить слой. Запустите GlyphDesk.exe из распакованной папки в обычном сеансе Windows.".into());
        }
        if layer.layered && unsafe { SetLayeredWindowAttributes(window, 0, 255, 2) } == 0 {
            unsafe { DestroyWindow(window); }
            return Err("Проводник не смог отобразить слой живых обоев.".into());
        }
        let overlay = Self { window, layer };
        overlay.position()?;
        Ok(overlay)
    }

    pub fn is_alive(&self) -> bool {
        unsafe { IsWindow(self.window) != 0 && GetParent(self.window) == self.layer.parent }
    }

    pub fn position(&self) -> Result<(), String> {
        let monitor = primary_monitor().monitor;
        let mut origin = Point { x: monitor.left, y: monitor.top };
        let result = unsafe {
            ScreenToClient(self.layer.parent, &mut origin);
            SetWindowPos(self.window, self.layer.insert_after, origin.x, origin.y,
                monitor.width(), monitor.height(), 0x0010)
        };
        if result == 0 {
            return Err("Не удалось разместить обои за значками.".into());
        }
        Ok(())
    }

    pub fn present(&self, frame: Arc<Frame>) {
        FRAME.with(|slot| *slot.borrow_mut() = Some(frame));
        unsafe {
            if IsWindowVisible(self.window) == 0 {
                SetWindowPos(self.window, self.layer.insert_after, 0, 0, 0, 0, 0x0053);
            }
            InvalidateRect(self.window, null(), 0);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if self.is_alive() {
            unsafe { DestroyWindow(self.window) };
        }
        FRAME.with(|frame| *frame.borrow_mut() = None);
    }
}

fn desktop_layer() -> Result<DesktopLayer, String> {
    let progman = unsafe { FindWindowW(wide("Progman").as_ptr(), null()) };
    if progman == 0 {
        return Err("Окно рабочего стола Проводника не найдено.".into());
    }
    let worker_class = wide("WorkerW");
    let raised = unsafe { GetWindowLongPtrW(progman, -20) & 0x00200000 != 0 };
    let existing_worker = unsafe { FindWindowExW(progman, 0, worker_class.as_ptr(), null()) };
    if !raised || existing_worker == 0 {
        let mut result = 0;
        // Explorer creates a wallpaper host when it raises the desktop icon view.
        unsafe { SendMessageTimeoutW(progman, 0x052c, 0x0d, 1, 0x0002, 500, &mut result) };
    }
    if raised {
        let icons = unsafe { FindWindowExW(progman, 0, wide("SHELLDLL_DefView").as_ptr(), null()) };
        if icons != 0 {
            return Ok(DesktopLayer { parent: progman, insert_after: icons, layered: true });
        }
    }
    let mut worker = 0;
    unsafe { EnumWindows(Some(find_worker), (&mut worker as *mut HWND) as isize) };
    if worker == 0 {
        return Err("Проводник не предоставил слой за значками. Файл можно сохранить через экспорт.".into());
    }
    Ok(DesktopLayer { parent: worker, insert_after: 1, layered: false }) // HWND_BOTTOM
}

unsafe extern "system" fn find_worker(window: HWND, output: isize) -> i32 {
    let icons = wide("SHELLDLL_DefView");
    let worker = wide("WorkerW");
    unsafe {
        if FindWindowExW(window, 0, icons.as_ptr(), null()) != 0 {
            let behind = FindWindowExW(0, window, worker.as_ptr(), null());
            if behind != 0 && FindWindowExW(behind, 0, icons.as_ptr(), null()) == 0 {
                *(output as *mut HWND) = behind;
                return 0;
            }
        }
    }
    1
}

unsafe extern "system" fn wallpaper_proc(window: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        0x0014 => 1, // WM_ERASEBKGND
        0x0084 => -1, // WM_NCHITTEST / HTTRANSPARENT
        0x0021 => 3, // WM_MOUSEACTIVATE / MA_NOACTIVATE
        0x000f => {
            let mut paint = Paint::default();
            let mut rect = Rect::default();
            let dc = unsafe { BeginPaint(window, &mut paint) };
            unsafe { GetClientRect(window, &mut rect) };
            FRAME.with(|slot| {
                if let Ok(frame) = slot.try_borrow() {
                    if let Some(frame) = frame.as_ref() {
                        let image = contain(rect, frame.width, frame.height);
                        for bar in [
                            Rect::new(0, 0, rect.width(), image.top),
                            Rect::new(0, image.bottom, rect.width(), rect.bottom - image.bottom),
                            Rect::new(0, image.top, image.left, image.height()),
                            Rect::new(image.right, image.top, rect.right - image.right, image.height()),
                        ] {
                            if bar.width() > 0 && bar.height() > 0 { fill(dc, bar, BLACK); }
                        }
                        draw_frame(dc, image, frame);
                    } else {
                        fill(dc, rect, BLACK);
                    }
                }
            });
            unsafe { EndPaint(window, &paint) };
            0
        }
        _ => unsafe { DefWindowProcW(window, msg, wparam, lparam) },
    }
}

pub fn contain(bounds: Rect, width: usize, height: usize) -> Rect {
    let scale = (bounds.width() as f64 / width as f64).min(bounds.height() as f64 / height as f64);
    let (w, h) = ((width as f64 * scale).round() as i32, (height as f64 * scale).round() as i32);
    Rect::new(bounds.left + (bounds.width() - w) / 2, bounds.top + (bounds.height() - h) / 2, w, h)
}

pub fn draw_frame(dc: HDC, bounds: Rect, frame: &Frame) {
    if bounds.width() <= 0 || bounds.height() <= 0 { return; }
    let info = BitmapInfo::bgra(frame.width, frame.height);
    unsafe {
        SetStretchBltMode(dc, 4); // HALFTONE
        StretchDIBits(dc, bounds.left, bounds.top, bounds.width(), bounds.height(), 0, 0,
            frame.width as i32, frame.height as i32, frame.pixels.as_ptr().cast(), &info, 0, COPY);
    }
}

pub fn fill(dc: HDC, rect: Rect, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &rect, brush);
        DeleteObject(brush);
    }
}

pub fn set_still_wallpaper(path: &Path) -> Result<(), String> {
    let mut path = wide_path(path);
    let ok = unsafe { SystemParametersInfoW(0x0014, 0, path.as_mut_ptr().cast(), 3) };
    if ok != 0 { Ok(()) }
    else { Err(format!("Windows не установила обои. {}", std::io::Error::last_os_error())) }
}

pub fn fullscreen_in_foreground() -> bool {
    let window = unsafe { GetForegroundWindow() };
    if window == 0 { return false; }
    let monitor = primary_monitor().monitor;
    let mut rect = Rect::default();
    let mut name = [0; 128];
    let len = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    let class = String::from_utf16_lossy(&name[..len.max(0) as usize]);
    !matches!(class.as_str(), "WorkerW" | "Progman" | "Shell_TrayWnd")
        && unsafe { GetWindowRect(window, &mut rect) != 0 }
        && rect.left <= monitor.left && rect.top <= monitor.top
        && rect.right >= monitor.right && rect.bottom >= monitor.bottom
}

fn tray_data(window: HWND) -> TrayData {
    let mut data: TrayData = unsafe { std::mem::zeroed() };
    data.size = std::mem::size_of::<TrayData>() as u32;
    data.window = window;
    data.id = 1;
    data.flags = 7;
    data.callback = TRAY_MESSAGE;
    data.icon = app_icon();
    let tip = wide("Glyph Desk — живые обои");
    data.tip[..tip.len()].copy_from_slice(&tip);
    data
}

pub fn add_tray(window: HWND) -> bool {
    (unsafe { Shell_NotifyIconW(0, &mut tray_data(window)) }) != 0
}

pub fn remove_tray(window: HWND) {
    unsafe { Shell_NotifyIconW(2, &mut tray_data(window)); }
}

pub fn tray_menu(window: HWND) -> i32 {
    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 { return 0; }
        AppendMenuW(menu, 0, 1, wide("Открыть Glyph Desk").as_ptr());
        AppendMenuW(menu, 0, 2, wide("Остановить живые обои").as_ptr());
        AppendMenuW(menu, 0x0800, 0, null());
        AppendMenuW(menu, 0, 3, wide("Выход").as_ptr());
        let mut cursor = Point::default();
        GetCursorPos(&mut cursor);
        SetForegroundWindow(window);
        let action = TrackPopupMenu(menu, 0x0102, cursor.x, cursor.y, 0, window, null());
        PostMessageW(window, 0, 0, 0);
        DestroyMenu(menu);
        action
    }
}
