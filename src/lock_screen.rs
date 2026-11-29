use crate::engine::Layers;
use crate::media::{self, Cancel, Export, Format, Result, Scene, Tools};
use crate::win::wide_path;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{NonNull, null_mut};
use std::thread;
use std::time::{Duration, Instant};

type Raw = *mut c_void;
type HResult = i32;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const LOCK_SCREEN: Guid = Guid(0x3ee9d3ad, 0xb607, 0x40ae, [0xb4, 0x26, 0x76, 0x31, 0xd9, 0x82, 0x12, 0x69]);
const RANDOM_ACCESS_STREAM: Guid = Guid(0x905a0fe1, 0xbc53, 0x11df, [0x8c, 0x49, 0x00, 0x1e, 0x4f, 0xc6, 0x86, 0xda]);
const ASYNC_INFO: Guid = Guid(0x00000036, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);

#[link(name = "runtimeobject")]
unsafe extern "system" {
    fn RoInitialize(kind: u32) -> HResult;
    fn RoUninitialize();
    fn WindowsCreateString(text: *const u16, len: u32, output: *mut Raw) -> HResult;
    fn WindowsDeleteString(text: Raw) -> HResult;
    fn RoGetActivationFactory(class: Raw, iid: *const Guid, output: *mut Raw) -> HResult;
}

#[link(name = "shcore")]
unsafe extern "system" {
    fn CreateRandomAccessStreamOnFile(path: *const u16, access: u32, iid: *const Guid, output: *mut Raw)
        -> HResult;
}

#[repr(C)]
struct Inspectable {
    query: unsafe extern "system" fn(Raw, *const Guid, *mut Raw) -> HResult,
    _add_ref: usize,
    release: unsafe extern "system" fn(Raw) -> u32,
    _inspectable_methods: [usize; 3],
}

#[repr(C)]
struct LockScreenStatics {
    _base: Inspectable,
    _file_methods: [usize; 3],
    set_stream: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> HResult,
}

#[repr(C)]
struct AsyncInfo {
    _base: Inspectable,
    _id: usize,
    status: unsafe extern "system" fn(Raw, *mut i32) -> HResult,
    error: unsafe extern "system" fn(Raw, *mut HResult) -> HResult,
    cancel: unsafe extern "system" fn(Raw) -> HResult,
}

#[repr(C)]
struct AsyncAction {
    _base: Inspectable,
    _completion: [usize; 2],
    get_results: unsafe extern "system" fn(Raw) -> HResult,
}

struct Runtime;

impl Runtime {
    fn initialize() -> Result<Self> {
        checked(unsafe { RoInitialize(1) }, "Не удалось запустить Windows Runtime")?;
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) { unsafe { RoUninitialize(); } }
}

struct HString(Raw);

impl HString {
    fn new(text: &[u16]) -> Result<Self> {
        let mut handle = null_mut();
        checked(unsafe { WindowsCreateString(text.as_ptr(), text.len() as u32, &mut handle) },
            "Не удалось подготовить путь для Windows")?;
        Ok(Self(handle))
    }
}

impl Drop for HString {
    fn drop(&mut self) { unsafe { WindowsDeleteString(self.0); } }
}

struct Interface(NonNull<c_void>);

impl Interface {
    fn receive(description: &str, call: impl FnOnce(*mut Raw) -> HResult) -> Result<Self> {
        let mut pointer = null_mut();
        checked(call(&mut pointer), description)?;
        NonNull::new(pointer).map(Self).ok_or_else(|| format!("{description}. Windows вернула пустой объект."))
    }

    fn factory(class: &str, iid: &Guid) -> Result<Self> {
        let name = HString::new(&class.encode_utf16().collect::<Vec<_>>())?;
        Self::receive("Windows API персонализации недоступен",
            |output| unsafe { RoGetActivationFactory(name.0, iid, output) })
    }

    fn raw(&self) -> Raw { self.0.as_ptr() }

    // The caller selects the vtable for the IID or return type that produced this interface.
    unsafe fn table<T>(&self) -> &T {
        unsafe { &**self.raw().cast::<*const T>() }
    }

    fn query(&self, iid: &Guid) -> Result<Self> {
        Self::receive("Не удалось получить состояние операции Windows",
            |output| unsafe { (self.table::<Inspectable>().query)(self.raw(), iid, output) })
    }
}

impl Drop for Interface {
    fn drop(&mut self) { unsafe { (self.table::<Inspectable>().release)(self.raw()); } }
}

fn checked(hr: HResult, description: &str) -> Result<()> {
    if hr >= 0 { Ok(()) } else { Err(format!("{description} (0x{:08X}).", hr as u32)) }
}

fn wait(operation: &Interface, cancel: &Cancel, description: &str) -> Result<()> {
    let info = operation.query(&ASYNC_INFO)?;
    let table = unsafe { info.table::<AsyncInfo>() };
    let limit = Instant::now() + Duration::from_secs(15);
    loop {
        let mut status = 0;
        checked(unsafe { (table.status)(info.raw(), &mut status) }, description)?;
        match status {
            1 => return Ok(()),
            2 => return Err("Операция Windows отменена.".into()),
            3 => {
                let mut error = 0;
                checked(unsafe { (table.error)(info.raw(), &mut error) }, description)?;
                checked(error, description)?;
                return Err(format!("{description}."));
            }
            0 => (),
            _ => return Err("Windows вернула неизвестное состояние операции.".into()),
        }
        if let Err(error) = cancel.check() {
            unsafe { (table.cancel)(info.raw()); }
            return Err(error);
        }
        if Instant::now() >= limit {
            unsafe { (table.cancel)(info.raw()); }
            return Err("Windows не завершила операцию вовремя.".into());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn image_stream(path: &Path) -> Result<Interface> {
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    let name = wide_path(&path);
    Interface::receive("Windows не смогла открыть подготовленный кадр", |output| unsafe {
        CreateRandomAccessStreamOnFile(name.as_ptr(), 0, &RANDOM_ACCESS_STREAM, output)
    })
}

pub fn prepare_frame(folder: &Path, scene: &Scene, layers: Layers, tools: &Tools,
    position: f64, cancel: &Cancel) -> Result<PathBuf>
{
    cancel.check()?;
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let path = folder.join(format!("GlyphDesk-{}.png", media::unique_name()));
    Export { scene, tools, layers, format: Format::Png, path: &path, position }.run(cancel, |_| ())?;
    Ok(path)
}

pub fn set_image(path: &Path, cancel: &Cancel) -> Result<()> {
    cancel.check()?;
    let _runtime = Runtime::initialize()?;
    let stream = image_stream(path)?;
    let factory = Interface::factory("Windows.System.UserProfile.LockScreen", &LOCK_SCREEN)?;
    cancel.check()?;
    let description = "Windows не разрешила изменить экран блокировки";
    let operation = Interface::receive(description, |output| unsafe {
        (factory.table::<LockScreenStatics>().set_stream)(factory.raw(), stream.raw(), output)
    })?;
    wait(&operation, cancel, description)?;
    checked(unsafe { (operation.table::<AsyncAction>().get_results)(operation.raw()) }, description)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_a_local_frame_via_the_windows_runtime() {
        let path = Path::new(env!("OUT_DIR")).join(format!("кадр-{}.png", crate::media::unique_name()));
        std::fs::write(&path, b"frame").unwrap();
        let _runtime = Runtime::initialize().unwrap();
        let result = image_stream(&path);
        let error = result.err();
        let _ = std::fs::remove_file(&path);
        assert!(error.is_none(), "{error:?}");
        assert!(Interface::factory("Windows.System.UserProfile.LockScreen", &LOCK_SCREEN).is_ok());
    }
}
