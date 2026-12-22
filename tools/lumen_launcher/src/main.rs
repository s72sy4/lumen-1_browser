#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const APP_ZIP: &[u8] = include_bytes!("../app.zip");
const ZIP_NAME: &str = "lumen-1_browser-win64";
const APP_NAME: &str = "Lumen-1 Browser";

fn main() {
    if let Err(err) = run() {
        show_error(&format!(
            "{APP_NAME} konnte nicht gestartet werden:\n\n{err}"
        ));
    }
}

fn run() -> Result<(), String> {
    if let Some(installed) = ensure_installed()? {
        let args: Vec<OsString> = std::env::args_os().skip(1).collect();
        let mut cmd = Command::new(&installed);
        if let Some(dir) = installed.parent() {
            cmd.current_dir(dir);
        }
        if !args.is_empty() {
            cmd.args(&args);
        }
        cmd.spawn()
            .map_err(|e| format!("Start der installierten Version fehlgeschlagen: {e}"))?;
        return Ok(());
    }

    let version = format!("{:016x}", fnv1a(APP_ZIP));
    let local = local_app_data().ok_or("LOCALAPPDATA nicht gefunden")?;
    let app_root = local.join("lumen-1_browser").join("app");
    let app_dir = app_root.join(&version);
    let root = app_dir.join(ZIP_NAME);
    let exe = root.join("bin").join("lumen-1_browser.exe");
    let marker = app_dir.join(".complete");

    if !marker.is_file() {
        if app_dir.exists() {
            let _ = fs::remove_dir_all(&app_dir);
        }
        fs::create_dir_all(&app_dir).map_err(|e| format!("Ordner anlegen: {e}"))?;
        extract(&app_dir)?;
        fs::write(&marker, b"ok").map_err(|e| format!("Marker schreiben: {e}"))?;
    }

    if !exe.is_file() {
        return Err(format!("lumen-1_browser.exe fehlt in {}", root.display()));
    }

    let mut path = root.join("bin").into_os_string();
    if let Some(old) = std::env::var_os("PATH") {
        path.push(";");
        path.push(old);
    }

    let mut cmd = Command::new(&exe);
    cmd.current_dir(&root)
        .env("PATH", path)
        .env(
            "GSETTINGS_SCHEMA_DIR",
            root.join("share").join("glib-2.0").join("schemas"),
        )
        .env(
            "GDK_PIXBUF_MODULE_FILE",
            root.join("lib")
                .join("gdk-pixbuf-2.0")
                .join("2.10.0")
                .join("loaders.cache"),
        )
        .env("XDG_DATA_DIRS", root.join("share"))
        .env("FONTCONFIG_FILE", root.join("etc").join("fonts").join("fonts.conf"));

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        cmd.args(args);
    }

    cmd.spawn()
        .map_err(|e| format!("Start fehlgeschlagen: {e}"))?;

    cleanup_old(&app_root, &version);
    Ok(())
}

fn ensure_installed() -> Result<Option<PathBuf>, String> {
    let current = std::env::current_exe().map_err(|e| format!("Programmpfad: {e}"))?;
    let current = fs::canonicalize(&current).unwrap_or(current);
    let local = local_app_data().ok_or("LOCALAPPDATA nicht gefunden")?;
    let install_dir = local.join("Programs").join(APP_NAME);
    let installed = install_dir.join(format!("{APP_NAME}.exe"));

    let same_file = installed
        .canonicalize()
        .map(|p| p == current)
        .unwrap_or(false);

    if same_file {
        let shortcut = start_menu_shortcut_path()?;
        if !shortcut.is_file() {
            create_shortcut(&installed, &shortcut, &install_dir)?;
        }
        return Ok(None);
    }

    fs::create_dir_all(&install_dir).map_err(|e| format!("Installationsordner: {e}"))?;
    let tmp = install_dir.join(format!("{APP_NAME}.new.exe"));
    let _ = fs::remove_file(&tmp);
    fs::copy(&current, &tmp).map_err(|e| format!("Programm kopieren: {e}"))?;
    if fs::rename(&tmp, &installed).is_err() {
        let _ = fs::remove_file(&tmp);
        fs::copy(&current, &installed).map_err(|e| {
            format!(
                "Installation nach {} fehlgeschlagen: {e}",
                installed.display()
            )
        })?;
    }
    let shortcut = start_menu_shortcut_path()?;
    create_shortcut(&installed, &shortcut, &install_dir)?;
    Ok(Some(installed))
}

fn start_menu_shortcut_path() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
        })
        .ok_or("APPDATA nicht gefunden")?;
    Ok(appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join(format!("{APP_NAME}.lnk")))
}

#[cfg(target_os = "windows")]
fn create_shortcut(target: &Path, shortcut: &Path, workdir: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    let target_w = wide(target);
    let workdir_w = wide(workdir);
    let shortcut_w = wide(shortcut);
    if let Some(parent) = shortcut.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Startmenü-Ordner: {e}"))?;
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Startmenü-Verknüpfung (ShellLink): {e}"))?;
        link.SetPath(&HSTRING::from_wide(&target_w[..target_w.len() - 1]))
            .map_err(|e| format!("Verknüpfung Ziel: {e}"))?;
        link.SetWorkingDirectory(&HSTRING::from_wide(&workdir_w[..workdir_w.len() - 1]))
            .map_err(|e| format!("Verknüpfung Arbeitsordner: {e}"))?;
        link.SetDescription(&HSTRING::from(APP_NAME))
            .map_err(|e| format!("Verknüpfung Beschreibung: {e}"))?;
        link.SetIconLocation(&HSTRING::from_wide(&target_w[..target_w.len() - 1]), 0)
            .map_err(|e| format!("Verknüpfung Icon: {e}"))?;
        let persist: IPersistFile = link
            .cast()
            .map_err(|e| format!("Verknüpfung speichern: {e}"))?;
        persist
            .Save(
                &HSTRING::from_wide(&shortcut_w[..shortcut_w.len() - 1]),
                true,
            )
            .map_err(|e| format!("Verknüpfung schreiben: {e}"))?;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn create_shortcut(_target: &Path, _shortcut: &Path, _workdir: &Path) -> Result<(), String> {
    Ok(())
}

fn extract(dest: &Path) -> Result<(), String> {
    let cursor = io::Cursor::new(APP_ZIP);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("ZIP öffnen: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP-Eintrag {i}: {e}"))?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)
                .map_err(|e| format!("Ordner {}: {e}", out.display()))?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Ordner {}: {e}", parent.display()))?;
            }
            let mut file =
                fs::File::create(&out).map_err(|e| format!("Datei {}: {e}", out.display()))?;
            io::copy(&mut entry, &mut file)
                .map_err(|e| format!("Schreiben {}: {e}", out.display()))?;
        }
    }
    Ok(())
}

fn cleanup_old(app_root: &Path, current: &str) {
    let Ok(entries) = fs::read_dir(app_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy() == current {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(|p| PathBuf::from(p).join("AppData").join("Local"))
    })
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in data {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(target_os = "windows")]
fn show_error(message: &str) {
    use std::os::windows::ffi::OsStrExt;
    let text: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let title: Vec<u16> = APP_NAME.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            0x0000_0010,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn show_error(message: &str) {
    eprintln!("{message}");
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *mut core::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        utype: u32,
    ) -> i32;
}
