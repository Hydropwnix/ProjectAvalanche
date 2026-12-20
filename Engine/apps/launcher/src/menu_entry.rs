use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ssx_update::disk::{Files, Found, Patient, bytes, look};

use crate::art::image::Picture;
use crate::link_handler::exec_quoted;

pub const ENTRY: &str = "project-avalanche.desktop";
const ICON: &str = "project-avalanche";
// PORT(choice): 64 KiB, the port's reader of the menu entry it finds in its place (the Desktop Entry Specification
// states no limit); the console had no menu entry.
const MAX_ENTRY: u64 = 64 * 1024;
// PORT(choice): the launcher's icon at the sizes of the hicolor theme's folders for programs, 16 to 512 pixels (48 is
// the one the Icon Theme Specification requires), scaled at the install from its 1024-pixel image
// (`launcher_icon_1024.png`, the crystal of the maintainer's logo of 2026-12-20; the same icon as the Windows
// program's `launcher_icon.ico`). A PC's menu; the console's dashboard had a tile of its own.
pub const SIZES: [usize; 8] = [16, 24, 32, 48, 64, 128, 256, 512];
const LOGO: &[u8] = include_bytes!("../../../assets/branding/launcher_icon_1024.png");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub data: PathBuf,
}

impl Places {
    pub fn this() -> Option<Self> {
        Self::of(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
    }

    pub fn of(data_home: Option<OsString>, home: Option<OsString>) -> Option<Self> {
        let whole = |var: Option<OsString>| var.map(PathBuf::from).filter(|path| path.is_absolute());
        let data = whole(data_home).or_else(|| whole(home).map(|home| home.join(".local").join("share")))?;
        Some(Self { data })
    }

    pub fn entry(&self) -> PathBuf {
        self.data.join("applications").join(ENTRY)
    }

    pub fn icon(&self, size: usize) -> PathBuf {
        let folder = self.data.join("icons").join("hicolor").join(format!("{size}x{size}")).join("apps");
        folder.join(format!("{ICON}.png"))
    }
}

fn exec_line(launcher: &Path) -> Option<String> {
    launcher.to_str().map(|_| format!("Exec={}", exec_quoted(launcher)))
}

pub fn entry(launcher: &Path) -> Option<String> {
    let exec = exec_line(launcher)?;
    Some(format!(
        "[Desktop Entry]\nType=Application\nVersion=1.5\nName=Project Avalanche\n\
         Comment=Starts SSX (2012) on this PC and keeps the game up to date\n\
         Comment[de]=Startet SSX (2012) auf diesem PC und hält das Spiel aktuell\n{exec}\nIcon={ICON}\n\
         Terminal=false\nCategories=Game;\nStartupWMClass=project-avalanche\n"
    ))
}

pub type Icon = (usize, Vec<u8>);

pub fn icons() -> Result<&'static [Icon], String> {
    static ICONS: OnceLock<Result<Vec<Icon>, String>> = OnceLock::new();
    let made = ICONS.get_or_init(|| {
        let logo = Picture::from_png(LOGO, "the logo").map_err(|e| e.to_string())?;
        SIZES.iter().map(|&size| Ok((size, logo.resize(size, size).png().map_err(|e| e.to_string())?))).collect()
    });
    made.as_deref().map_err(Clone::clone)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Nobody,
    Ours,
    Other,
}

pub fn whose(places: &Places, launcher: &Path) -> Result<Whose, String> {
    let path = places.entry();
    let text = match bytes(&path, MAX_ENTRY) {
        Ok(None) => return Ok(Whose::Nobody),
        Ok(Some(text)) => text,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => return Ok(Whose::Other),
        Err(e) => return Err(e.to_string()),
    };
    let ours = exec_line(launcher).is_some_and(|exec| String::from_utf8_lossy(&text).lines().any(|line| line == exec));
    Ok(if ours { Whose::Ours } else { Whose::Other })
}

pub fn write(places: &Places, launcher: &Path, icons: &[Icon], files: &dyn Files) -> Result<(), String> {
    let text = entry(launcher).ok_or("The folder's path is not UTF-8 text, which a menu entry needs.")?;
    let disk = Patient::new(files);
    let put = |path: &Path, bytes: &[u8]| -> Result<(), String> {
        let folder = path.parent().ok_or("no folder")?;
        disk.run(|f| f.make_folder(folder)).map_err(|e| e.to_string())?;
        disk.run(|f| f.write(path, bytes)).map_err(|e| e.to_string())
    };
    for (size, png) in icons {
        put(&places.icon(*size), png)?;
    }
    put(&places.entry(), text.as_bytes())
}

pub fn validate(path: &Path) -> Option<Result<(), String>> {
    match std::process::Command::new("desktop-file-validate").arg(path).output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(Err(format!("desktop-file-validate did not run: {e}"))),
        Ok(out) if out.status.success() => Some(Ok(())),
        Ok(out) => {
            let said = [out.stdout, out.stderr].concat();
            Some(Err(String::from_utf8_lossy(&said[..said.len().min(2000)]).trim().to_owned()))
        }
    }
}

pub fn remove(places: &Places, launcher: &Path, files: &dyn Files) -> Result<bool, String> {
    let disk = Patient::new(files);
    let entry = match whose(places, launcher)? {
        Whose::Other => return Ok(false),
        Whose::Ours => {
            disk.run(|f| f.remove(&places.entry())).map_err(|e| e.to_string())?;
            true
        }
        Whose::Nobody => false,
    };
    let mut icons = false;
    for size in SIZES {
        let path = places.icon(size);
        if matches!(look(&path), Ok(Found::File(_))) {
            disk.run(|f| f.remove(&path)).map_err(|e| e.to_string())?;
            icons = true;
        }
    }
    Ok(entry || icons)
}

#[cfg(test)]
mod tests;
