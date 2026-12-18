use std::{
    ffi::OsStr,
    fs, io,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr::null_mut,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::{SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW},
    UI::Shell::*,
};

pub fn system_dir() -> PathBuf {
    let mut b = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(b.as_mut_ptr(), 512) };
    PathBuf::from(String::from_utf16_lossy(&b[..(n as usize).min(512)]))
}
fn folder(kind: u32) -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    let status =
        unsafe { SHGetFolderPathW(null_mut(), kind as i32, null_mut(), 0, buf.as_mut_ptr()) };
    (status == 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf).trim_end_matches('\0')))
}
pub fn ext(p: &Path, kind: &str) -> bool {
    p.extension().is_some_and(|s| s.eq_ignore_ascii_case(kind))
}
pub fn name(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn discover(dir: &Path) -> Vec<PathBuf> {
    fn visit(p: &Path, depth: usize, remaining: &mut usize, out: &mut Vec<PathBuf>) {
        if depth > 8 || *remaining == 0 {
            return;
        }
        let Ok(entries) = fs::read_dir(p) else { return };
        for entry in entries.flatten() {
            if *remaining == 0 || out.len() >= 512 {
                break;
            }
            *remaining -= 1;
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with(['@', '.']) {
                continue;
            }
            let Ok(m) = entry.metadata() else { continue };
            if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            if m.is_dir() {
                visit(&path, depth + 1, remaining, out)
            } else if ext(&path, "ini")
                && m.len() <= 2_097_152
                && !entry.file_name().eq_ignore_ascii_case("desktop.ini")
            {
                out.push(path)
            }
        }
    }
    let mut out = vec![];
    visit(dir, 0, &mut 8192, &mut out);
    out.sort();
    out
}
pub struct Library {
    pub root: PathBuf,
    pub skins: PathBuf,
    pub rain: Option<PathBuf>,
}
pub const PREVIOUS_LAYOUT: u8 = 4;
impl Library {
    pub fn open(temp: Option<PathBuf>) -> io::Result<Self> {
        let root = match temp {
            Some(p) => p,
            None => {
                let exe = std::env::current_exe()?;
                if exe.with_file_name("portable.ini").is_file() {
                    exe.parent().unwrap().to_owned()
                } else {
                    folder(CSIDL_LOCAL_APPDATA)
                        .ok_or(io::ErrorKind::NotFound)?
                        .join("RWidget")
                }
            }
        };
        let skins = root.join("Skins");
        for (name, content) in [
            ("Pulse/Pulse.ini", include_str!("../Skins/Pulse/Pulse.ini")),
            (
                "Pulse/@Resources/Palette.inc",
                include_str!("../Skins/Pulse/@Resources/Palette.inc"),
            ),
            ("Orbit/Orbit.ini", include_str!("../Skins/Orbit/Orbit.ini")),
            ("Flow/Flow.ini", include_str!("../Skins/Flow/Flow.ini")),
        ] {
            let path = skins.join(name);
            if !path.exists() {
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(path, content)?;
            }
        }
        let rain = folder(CSIDL_PERSONAL)
            .map(|p| p.join("Rainmeter/Skins"))
            .filter(|p| p.is_dir());
        Ok(Self { root, skins, rain })
    }
    pub fn layout(&self, id: u8) -> PathBuf {
        self.root.join(match id {
            0 => "session.tsv".into(),
            PREVIOUS_LAYOUT => "previous.tsv".into(),
            _ => format!("layout-{id}.tsv"),
        })
    }
    pub fn save<'a>(
        &self,
        id: u8,
        positions: impl Iterator<Item = &'a Position>,
    ) -> io::Result<()> {
        let data = positions
            .map(|pos| pos.encode(&self.skins))
            .collect::<String>();
        let target = self.layout(id);
        let temp = target.with_extension("tmp");
        fs::write(&temp, data)?;
        fs::rename(temp, target)
    }
    pub fn read(&self, id: u8) -> io::Result<Vec<Position>> {
        Ok(fs::read_to_string(self.layout(id))?
            .lines()
            .filter_map(|s| Position::parse(s, &self.skins))
            .take(64)
            .collect())
    }
    pub fn import(&self, path: &Path) -> Result<PathBuf, String> {
        if !crate::ini::local(path) || !ext(path, "rmskin") {
            return Err("Chọn gói .rmskin cục bộ".into());
        }
        if fs::metadata(path).map_err(|e| e.to_string())?.len() > 134_217_728 {
            return Err("Gói lớn hơn 128 MiB".into());
        }
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let staging = self.skins.join(format!(".import-{id}"));
        fs::create_dir(&staging).map_err(|e| e.to_string())?;
        let unpack = || {
            let result = Command::new(system_dir().join("WindowsPowerShell/v1.0/powershell.exe"))
                .args([
                    "-NoLogo",
                    "-NonInteractive",
                    "-NoProfile",
                    "-Command",
                    include_str!("import.ps1"),
                ])
                .env("RWIDGET_ARCHIVE", path)
                .env("RWIDGET_STAGE", &staging)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| e.to_string())?;
            if !result.status.success() {
                return Err(format!(
                    "Không nhập được gói\n{}",
                    String::from_utf8_lossy(&result.stderr)
                        .lines()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
            let mut dest = self.skins.join(format!("Imported-{id}"));
            let base = path.file_stem().unwrap_or(OsStr::new("Skin"));
            let candidate = self.skins.join(base);
            if !candidate.exists() && !base.to_string_lossy().starts_with(['.', '@']) {
                dest = candidate
            }
            fs::rename(&staging, &dest).map_err(|e| e.to_string())?;
            Ok(dest)
        };
        let result = unpack();
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        result
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub file: PathBuf,
    pub x: i32,
    pub y: i32,
    pub zoom: i32,
    pub alpha: u8,
    pub z: i32,
    pub locked: bool,
    pub through: bool,
}
impl Position {
    pub fn new(file: PathBuf, x: i32, y: i32) -> Self {
        Self {
            file,
            x,
            y,
            zoom: 100,
            alpha: 255,
            z: 0,
            locked: false,
            through: false,
        }
    }
    fn encode(&self, skins: &Path) -> String {
        // Keep locally imported skins portable. External INIs stay absolute.
        let file = self.file.strip_prefix(skins).unwrap_or(&self.file);
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            self.x,
            self.y,
            self.zoom,
            self.alpha,
            self.z,
            self.locked,
            self.through,
            file.display()
        )
    }
    fn parse(line: &str, skins: &Path) -> Option<Self> {
        let mut cols = line.split('\t');
        let mut int = || cols.next()?.parse::<i32>().ok();
        let (x, y, zoom, alpha, z) = (
            int()?.clamp(-100000, 100000),
            int()?.clamp(-100000, 100000),
            int()?.clamp(25, 400),
            int()?.clamp(25, 255) as u8,
            int()?.clamp(-1, 1),
        );
        let locked = cols.next()?.parse().ok()?;
        let through = cols.next()?.parse().ok()?;
        let mut file = PathBuf::from(cols.next()?);
        if file.is_relative() {
            if !file
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return None;
            }
            file = skins.join(file);
        }
        ext(&file, "ini").then_some(Self {
            file,
            x,
            y,
            zoom,
            alpha,
            z,
            locked,
            through,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_roundtrip() {
        let mut pos = Position::new(PathBuf::from(r"C:\Đồng hồ\時計.ini"), -1600, 74);
        pos.through = true;
        let a = Path::new(r"C:\RWidget\Skins");
        let b = Path::new(r"D:\Portable\Skins");
        assert_eq!(
            Some(pos.clone()),
            Position::parse(pos.encode(a).trim_end(), b)
        );
        assert!(Position::parse("missing", a).is_none());
        pos.file = a.join("Flat Blue Theme/Date/Date.ini");
        let line = pos.encode(a);
        assert!(!line.contains(r"C:\"));
        pos.file = b.join("Flat Blue Theme/Date/Date.ini");
        assert_eq!(Position::parse(line.trim_end(), b), Some(pos));
        assert!(Position::parse(&line.replace("Flat Blue Theme", ".."), b).is_none());
    }
}
#[cfg(test)]
#[test]
fn package_import() {
    let root = std::env::current_dir()
        .unwrap()
        .join(format!("target/package-{}", std::process::id()));
    let library = Library::open(Some(root.clone())).unwrap();
    // Synthetic ZIP with a Rainmeter-style trailer and untrusted, inert entries.
    let script = r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.IO.Compression
$path=$env:PACKAGE
$archive=[IO.Compression.ZipFile]::Open($path,[IO.Compression.ZipArchiveMode]::Create)
try {
    foreach($name in @('Skins/Test/Widget.ini','Skins/Test/@Resources/Vars.inc','Skins/Test/test.dll','Skins/Test/run.exe','Skins/Test/x.lua','Plugins/Test.dll')){
        $file=$archive.CreateEntry($name)
        $f=$file.Open()
        $f.WriteByte(65)
        $f.Dispose()
    }
    if($env:BAD -eq '1'){[void]$archive.CreateEntry('Skins/../escaped.ini')}
} finally { $archive.Dispose() }
$file=[IO.File]::OpenWrite($path)
$file.Position=$file.Length
$bytes=[BitConverter]::GetBytes([int64]$file.Length)+[byte]0+[Text.Encoding]::ASCII.GetBytes("RMSKIN"+[char]0)
$file.Write($bytes,0,$bytes.Length)
$file.Dispose()
"#;
    for bad in [false, true] {
        let path = root.join(if bad {
            "bad.rmskin"
        } else {
            "Gói thử.rmskin"
        });
        let status = Command::new(system_dir().join("WindowsPowerShell/v1.0/powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("PACKAGE", &path)
            .env("BAD", if bad { "1" } else { "0" })
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap();
        assert!(status.success());
        let result = library.import(&path);
        if bad {
            assert!(result.is_err());
            assert!(!library.skins.join("escaped.ini").exists());
        } else {
            let dir = result.unwrap();
            assert!(dir.join("Test/Widget.ini").is_file());
            assert!(dir.join("Test/@Resources/Vars.inc").is_file());
            assert!(!dir.join("Plugins").exists());
            assert_eq!(fs::read_dir(dir.join("Test")).unwrap().count(), 2);
        }
    }
    fs::remove_dir_all(root).unwrap();
}
