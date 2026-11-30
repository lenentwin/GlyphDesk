#![windows_subsystem = "windows"]
use std::{fs, io};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("GLYPH_DESK_INSTALL_VERSION");
const FILES: &[(&str, &[u8])] = include!(env!("GLYPH_DESK_INSTALL_PAYLOAD"));

fn install_files(base: &Path) -> io::Result<PathBuf> {
    let destination = base.join(VERSION);
    let matches = || FILES.iter().all(|(name, bytes)| {
        fs::read(destination.join(name)).is_ok_and(|contents| contents == *bytes)
    });
    if destination.exists() {
        return if matches() { Ok(destination) } else {
            Err(io::Error::new(io::ErrorKind::AlreadyExists,
                format!("Папка уже существует и содержит другие файлы: {}", destination.display())))
        };
    }

    fs::create_dir_all(base)?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let pending = base.join(format!(".setup-{}-{timestamp}", std::process::id()));
    fs::create_dir(&pending)?;
    let copied = (|| {
        for (name, bytes) in FILES {
            let path = pending.join(name);
            if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
            fs::write(path, bytes)?;
        }
        match fs::rename(&pending, &destination) {
            Ok(()) => Ok(()),
            Err(_) if matches() => Ok(()),
            Err(error) => Err(error),
        }
    })();
    let _ = fs::remove_dir_all(&pending);
    copied?;
    Ok(destination)
}

fn shortcut(directory: &Path) -> io::Result<()> {
    let system = std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("Не найдена папка Windows."))?;
    let powershell = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let script = r#"
$ErrorActionPreference = 'Stop'
$shell = New-Object -ComObject WScript.Shell
$desktop = $shell.SpecialFolders.Item('Desktop')
if (-not $desktop) { throw 'Desktop folder unavailable' }
$link = $shell.CreateShortcut((Join-Path $desktop 'Glyph Desk.lnk'))
$link.TargetPath = Join-Path $env:GLYPH_DESK_INSTALL_DIR 'GlyphDesk.exe'
$link.WorkingDirectory = $env:GLYPH_DESK_INSTALL_DIR
$link.Description = 'Glyph Desk'
$link.Save()
"#;
    let result = Command::new(powershell).args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("GLYPH_DESK_INSTALL_DIR", directory).creation_flags(0x08000000).output()?;
    if result.status.success() { return Ok(()); }
    Err(io::Error::other(format!("Не удалось создать ярлык. {}", String::from_utf8_lossy(&result.stderr).trim())))
}

fn install() -> io::Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("Не найдена папка данных пользователя."))?;
    let directory = install_files(&PathBuf::from(local).join("Programs").join("GlyphDesk"))?;
    shortcut(&directory).map_err(|error| io::Error::other(format!("Файлы установлены в {}.\n\n{error}", directory.display())))?;
    Ok(directory)
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: isize, text: *const u16, title: *const u16, flags: u32) -> i32;
}

fn show(text: &str, flags: u32) -> i32 {
    let text: Vec<_> = text.encode_utf16().chain([0]).collect();
    let title: Vec<_> = format!("Установка Glyph Desk {VERSION}").encode_utf16().chain([0]).collect();
    unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), flags) }
}

fn main() {
    if show("Установить Glyph Desk и создать ярлык на рабочем столе?", 0x21) != 1 { return; }
    match install() {
        Ok(directory) => {
            show(&format!("Glyph Desk установлен. Ярлык добавлен на рабочий стол.\n\n{}", directory.display()), 0x40);
        }
        Err(error) => {
            show(&error.to_string(), 0x10);
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_complete_payload_and_can_be_retried() {
        let base = PathBuf::from(std::env::var_os("GLYPH_DESK_INSTALL_TEST_DIR").unwrap());
        let installed = install_files(&base).unwrap();
        assert_eq!(install_files(&base).unwrap(), installed);
        assert!(installed.join("GlyphDesk.exe").is_file());
        assert!(installed.join("media/ffmpeg.exe").is_file());
        assert!(installed.join("media/ffprobe.exe").is_file());
    }
}
