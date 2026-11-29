use crate::media::Result;
use crate::win::wide;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;

pub const FLAG: &str = "--startup";
const CURRENT_USER: isize = 0x80000001u32 as i32 as isize;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "GlyphDesk";

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(key: isize, subkey: *const u16, name: *const u16, flags: u32,
        kind: *mut u32, data: *mut c_void, bytes: *mut u32) -> i32;
    fn RegSetKeyValueW(key: isize, subkey: *const u16, name: *const u16, kind: u32,
        data: *const c_void, bytes: u32) -> i32;
    fn RegDeleteKeyValueW(key: isize, subkey: *const u16, name: *const u16) -> i32;
}

pub fn configured() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false; };
    let Ok(expected) = command(&exe) else { return false; };
    let mut data = [0u16; 261];
    let mut bytes = std::mem::size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(VALUE_NAME).as_ptr(),
            2, null_mut(), data.as_mut_ptr().cast(), &mut bytes)
    };
    status == 0 && data.get(..bytes as usize / 2) == Some(expected.as_slice())
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    let key = wide(RUN_KEY);
    let name = wide(VALUE_NAME);
    let status = if enabled {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let data = command(&exe)?;
        unsafe {
            RegSetKeyValueW(CURRENT_USER, key.as_ptr(), name.as_ptr(), 1,
                data.as_ptr().cast(), std::mem::size_of_val(data.as_slice()) as u32)
        }
    } else {
        let status = unsafe { RegDeleteKeyValueW(CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        if status == 2 { 0 } else { status }
    };
    if status == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(status).to_string()) }
}

fn command(exe: &Path) -> Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let mut command = vec![u16::from(b'"')];
    command.extend(exe.as_os_str().encode_wide());
    command.extend(format!("\" {FLAG}").encode_utf16());
    if command.len() > 260 {
        return Err("Для автозапуска переместите папку Glyph Desk в более короткий путь.".into());
    }
    command.push(0);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_the_executable_and_keeps_the_startup_argument_separate() {
        let exe = Path::new(r"C:\Живые обои\Glyph Desk\GlyphDesk.exe");
        let command = command(exe).unwrap();
        assert_eq!(command.last(), Some(&0));
        assert_eq!(String::from_utf16(&command[..command.len() - 1]).unwrap(),
            "\"C:\\Живые обои\\Glyph Desk\\GlyphDesk.exe\" --startup");
    }
}
