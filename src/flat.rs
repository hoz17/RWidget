//! Layouts for DD-921's Flat Blue Theme 1.2f. Positions are not shipped in the
//! archive. Both desktop mode and the PNG preview use the same independent INIs.
use crate::{
    app,
    engine::Engine,
    graphics::{Area, Canvas, Image},
    library::{self, Library, Position},
    render::Renderer,
    shell, wide,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::{Power::SetSuspendState, Shutdown::LockWorkStation},
    UI::WindowsAndMessaging::*,
};

pub const DIR: &str = "Flat Blue Theme";
const CLOCK: &str = "Time/24h/Time - Blue.ini";
const WALL: &str = "Wallpaper 3840x2160.jpg";

pub fn locate(base: &Path) -> Option<PathBuf> {
    let valid = |root: &Path| {
        root.join(CLOCK).is_file() && root.join("Visualizer/Visualizer.ini").is_file()
    };
    if valid(base) {
        return Some(base.to_owned());
    }
    let direct = base.join(DIR);
    if valid(&direct) {
        return Some(direct);
    }
    std::fs::read_dir(base)
        .ok()?
        .flatten()
        .take(512)
        .map(|f| f.path().join(DIR))
        .find(|p| valid(p))
}
pub fn installed(lib: &Library) -> Option<PathBuf> {
    locate(&lib.skins).or_else(|| lib.rain.as_deref().and_then(locate))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    Classic,
    Strip,
}
pub fn positions(root: &Path, work: RECT, dpi: f32, layout: Layout) -> Vec<Position> {
    let w = (work.right - work.left) as f32;
    let h = (work.bottom - work.top) as f32;
    let factor = (w / 1200.).min(h / 740.);
    let mut out = vec![];
    let mut place = |file: &str, x: f32, y: f32, width: f32, height: f32, k: f32| {
        let mut pos = Position::new(root.join(file), 0, 0);
        pos.zoom = (k * 100. / dpi).round().clamp(25., 400.) as i32;
        let scale = pos.zoom as f32 * dpi / 100.;
        pos.x = work.left + (x * w - width * scale / 2.).round() as i32;
        pos.y = work.top + (y * h - height * scale / 2.).round() as i32;
        if file.starts_with("Filler/") {
            pos.z = -1;
            pos.through = true
        }
        out.push(pos);
    };
    let classic = layout == Layout::Classic;
    let (bars_width, bars_height) = SETTINGS.with_borrow(|prefs| {
        let get = |key: &str, default: f32| {
            prefs
                .get(key)
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(default)
        };
        (
            (get("barwidth", 8.) + get("bargap", 7.))
                * get("scalevisualizer", 0.8)
                * get("barcount", 75.),
            get("barheight", 150.),
        )
    });
    if !classic {
        place("Filler/Filler 1920.ini", 0.5, 0.661, 1920., 150., w / 1920.);
    }
    place(
        "Visualizer/Visualizer.ini",
        0.5,
        if classic { 0.19 } else { 0.435 },
        bars_width,
        bars_height,
        factor
            .min(w * 0.97 / bars_width)
            .min(h * 0.235 / bars_height),
    );
    place(
        CLOCK,
        0.5,
        if classic { 0.485 } else { 0.23 },
        450.,
        185.,
        factor,
    );
    place(
        "Date/Date.ini",
        0.5,
        if classic { 0.747 } else { 0.065 },
        600.,
        45.,
        factor,
    );
    let left = if classic { 0.067 } else { 0.069 };
    let y = if classic { 0.404 } else { 0.661 };
    place("Weather/Weather C.ini", left, y, 142., 52., factor);
    place("Volume/Volume.ini", left + 0.074, y, 72., 72., factor * 0.8);
    place("Wifi/Wifi.ini", left + 0.118, y, 72., 72., factor * 0.8);
    place("Power/Power.ini", 0.917, y, 140., 40., factor);
    let stats = if classic {
        [
            ("RAM/RAM", 0.16, 0.53),
            ("Battery/Battery", 0.84, 0.53),
            ("Wireless/Wireless", 0.272, 0.646),
            ("CPU/CPU", 0.5, 0.646),
            ("Swap/Swap", 0.728, 0.646),
        ]
    } else {
        [
            ("Wireless/Wireless", 0.32, 0.627),
            ("CPU/CPU", 0.5, 0.627),
            ("Swap/Swap", 0.68, 0.627),
            ("RAM/RAM", 0.32, 0.695),
            ("Battery/Battery", 0.5, 0.695),
        ]
    };
    for (part, x, y) in stats {
        place(&format!("System/{part}.ini"), x, y, 196., 35., factor);
    }
    if !classic {
        place("System/HDD C/HDD.ini", 0.68, 0.695, 196., 35., factor)
    }
    out
}

pub fn preview(base: &Path, dest: &Path, layout: Layout) -> Result<(), String> {
    let root = locate(base).ok_or("Không thấy Flat Blue Theme")?;
    let (width, height) = (1440, 900);
    let full = Canvas::new(width, height)?;
    full.clear(1.);
    let bg = Image::load(&root.join(WALL)).ok_or("Không thấy hình nền")?;
    full.image(
        &bg,
        Area::new(0., 0., width as f32, height as f32),
        Area::new(0., 0., bg.width, bg.height),
        0xffffffff,
    );
    let mut items = vec![];
    for pos in positions(
        &root,
        RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        },
        1.,
        layout,
    ) {
        let e = Engine::open(&pos.file, app::vars())?;
        items.push((pos, e));
    }
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(30));
        for (_, e) in &mut items {
            if e.interval.is_some_and(|ms| ms < 100) {
                e.update();
            }
        }
    }
    for (pos, mut e) in items {
        e.update();
        let mut view = Renderer::new(&e.cfg)?;
        view.paint(&e, pos.zoom as f32 / 100.)?;
        full.blit(&view.surface, pos.x, pos.y)?;
        eprintln!(
            "{}: {} x {} at {}, {}",
            library::name(&pos.file),
            view.surface.width,
            view.surface.height,
            pos.x,
            pos.y
        );
        for msg in e.issues().chain(&view.missing) {
            eprintln!("{msg}")
        }
    }
    full.save(dest)
}

fn confirm(h: HWND, text: &str) -> bool {
    unsafe {
        MessageBoxW(
            h,
            wide(text).as_ptr(),
            wide("RWidget · Flat Blue").as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        ) == IDYES
    }
}

pub fn wallpaper(h: HWND, root: &Path) -> Result<(), String> {
    let file = root.join(WALL);
    if !file.is_file() {
        return Err("Không có hình nền trong gói".into());
    }
    if confirm(
        h,
        "Đổi hình nền desktop Windows sang ảnh trong gói Flat Blue?",
    ) {
        let mut path = wide(&file.to_string_lossy());
        if unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                path.as_mut_ptr().cast(),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}
#[derive(Debug, PartialEq)]
enum Button {
    Wifi,
    Sleep,
    Lock,
    Shutdown,
    Restart,
}
pub fn recognized(action: &str) -> bool {
    button(action).is_some()
}
fn button(action: &str) -> Option<Button> {
    let clean = action.trim().to_ascii_lowercase();
    let body = clean
        .strip_prefix("!execute ")
        .unwrap_or(&clean)
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    Some(match body {
        r#""control.exe" "ncpa.cpl""# => Button::Wifi,
        r"%windir%\system32\rundll32.exe powrprof.dll,setsuspendstate 0,1,0" => Button::Sleep,
        r"%windir%\system32\rundll32.exe user32.dll lockworkstation" => Button::Lock,
        r"%systemroot%\system32\shutdown.exe -s -t 00" => Button::Shutdown,
        r"%windir%\system32\shutdown.exe -r -t 00" => Button::Restart,
        _ => return None,
    })
}
// Match the four exact legacy commands to fixed operations. No input string is
// ever executed, and no automatic or hover action can trigger a power operation.
pub fn click(h: HWND, raw: &str) -> Result<bool, String> {
    let Some(which) = button(raw) else {
        return Ok(false);
    };
    let dir = library::system_dir();
    if which == Button::Wifi {
        Command::new(dir.join("control.exe"))
            .arg(dir.join("ncpa.cpl"))
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(true);
    }
    let prompt = match which {
        Button::Sleep => "Đưa máy tính vào chế độ ngủ?",
        Button::Lock => "Khóa phiên Windows hiện tại?",
        Button::Shutdown => "Tắt máy tính ngay? Hãy lưu tài liệu đang làm trước khi đồng ý.",
        Button::Restart => {
            "Khởi động lại Windows ngay? Hãy lưu tài liệu đang làm trước khi đồng ý."
        }
        Button::Wifi => unreachable!(),
    };
    if confirm(h, prompt) {
        let success = match which {
            Button::Sleep => unsafe { SetSuspendState(0, 0, 0) != 0 },
            Button::Lock => unsafe { LockWorkStation() != 0 },
            Button::Shutdown | Button::Restart => {
                use std::os::windows::process::CommandExt;
                Command::new(dir.join("shutdown.exe"))
                    .args([
                        if which == Button::Shutdown {
                            "/s"
                        } else {
                            "/r"
                        },
                        "/t",
                        "0",
                    ])
                    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                    .status()
                    .map_err(|e| e.to_string())?
                    .success()
            }
            Button::Wifi => false,
        };
        if !success {
            shell::alert(h, "Windows không thực hiện được yêu cầu.")
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn allowlist() {
        assert_eq!(
            button(r"!Execute [%windir%\System32\shutdown.exe -r -t 00]"),
            Some(Button::Restart)
        );
        assert_eq!(
            button(r"!Execute [%windir%\System32\shutdown.exe -r -t 00] junk"),
            None
        );
        assert_eq!(button(r#"["test.exe"]"#), None)
    }
    #[test]
    fn layouts() {
        for (right, bottom, dpi) in [(1920, 1040, 1.), (1366, 728, 1.25), (3840, 2100, 1.5)] {
            let area = RECT {
                left: 0,
                top: 0,
                right,
                bottom,
            };
            let list = positions(Path::new("Flat Blue Theme"), area, dpi, Layout::Classic);
            assert_eq!(list.len(), 12);
            assert!(list
                .iter()
                .all(|p| p.x >= 0 && p.x < right && p.y >= 0 && p.y < bottom))
        }
    }
}
// Flat Blue's settings use InputText and !WriteKeyValue. Keep preferences in
// RWidget's own data folder. A skin cannot choose the file name or inject INI.
use crate::ini::{Config, Vars};
use std::cell::RefCell;
thread_local! {static SETTINGS:RefCell<Vars>=RefCell::new(Vars::new());}
fn limits(key: &str) -> Option<(f32, f32)> {
    Some(match key {
        "scalevisualizer" | "scalesonginformation" => (0.1, 2.),
        "barheight" => (5., 700.),
        "barwidth" => (1., 24.),
        "bargap" => (0., 18.),
        "barcount" => (1., 100.),
        "averagesize" => (1., 64.),
        "sensitivity" => (1., 120.),
        "fftsize" => (128., 16384.),
        _ => return None,
    })
}
fn valid(key: &str, value: &str) -> bool {
    if key == "color" {
        return (3..=4).contains(&value.split(',').count())
            && value.split(',').all(|c| c.trim().parse::<u8>().is_ok());
    }
    if key == "preferredplayer" {
        return matches!(
            value,
            "aimp"
                | "foobar2000"
                | "itunes"
                | "winamp"
                | "vlc"
                | "wmplayer"
                | "mediamonkey"
                | "musicbee"
                | "media center"
                | "spotify"
        );
    }
    let Some((min, max)) = limits(key) else {
        return false;
    };
    value
        .parse::<f32>()
        .is_ok_and(|v| (min..=max).contains(&v) && (key.starts_with("scale") || v.fract() == 0.))
}
pub fn read_settings(lib: &Library) {
    let settings = std::fs::read_to_string(lib.root.join("flat-blue.conf")).unwrap_or_default();
    SETTINGS.with_borrow_mut(|prefs| {
        prefs.clear();
        for (key, value) in settings.lines().filter_map(|s| s.split_once('=')) {
            if valid(key, value) {
                prefs.insert(key.into(), value.into());
            }
        }
    });
}
pub fn apply_settings(c: &mut Config) {
    if !c.root.ends_with(DIR) {
        return;
    }
    SETTINGS.with_borrow(|p| c.vars.extend(p.clone()));
}
pub fn store(lib: &Library, change: Option<(String, String)>) -> Result<(), String> {
    let mut values = SETTINGS.with_borrow(Clone::clone);
    if let Some((k, v)) = change {
        if !valid(&k, &v) {
            return Err(format!("Giá trị không hợp lệ cho {k}"));
        }
        values.insert(k, v);
    } else {
        values.clear()
    }
    let mut lines = values
        .iter()
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect::<Vec<_>>();
    lines.sort();
    std::fs::write(lib.root.join("flat-blue.conf"), lines.concat()).map_err(|e| e.to_string())?;
    SETTINGS.with_borrow_mut(|p| *p = values);
    Ok(())
}

pub enum Setting {
    Page(&'static str),
    Close,
    Value(String, String),
    Number(String, String),
}
pub fn is_settings(c: &Config) -> bool {
    c.root.ends_with(DIR)
        && c.file
            .parent()
            .is_some_and(|p| p.ends_with("Settings visualizer"))
}
pub fn setting(c: &Config, name: &str) -> Option<Setting> {
    if !is_settings(c) {
        return None;
    }
    let name = name.to_ascii_lowercase();
    let meter = c.section(&name)?;
    let action = meter.get("leftmouseupaction");
    let key = if name == "meterbarheight" {
        "barheight"
    } else {
        name.strip_prefix("meter")
            .and_then(|s| s.strip_suffix("box"))
            .unwrap_or("")
    };
    if limits(key).is_some() {
        return Some(Setting::Number(key.to_string(), c.vars.get(key)?.clone()));
    }
    if let Some(v) = action
        .strip_prefix("[!WriteKeyValue Variables Color ")
        .and_then(|s| s.split_whitespace().next())
    {
        let value = if let Some(k) = v.strip_prefix("#*").and_then(|v| v.strip_suffix("*#")) {
            c.vars.get(&k.to_lowercase())?.clone()
        } else {
            v.to_string()
        };
        return valid("color", &value).then(|| Setting::Value("color".into(), value));
    }
    if let Some(n) = name
        .strip_prefix("meterbuttonbg")
        .and_then(|v| v.parse::<usize>().ok())
    {
        let id = [
            "aimp",
            "foobar2000",
            "itunes",
            "winamp",
            "vlc",
            "wmplayer",
            "mediamonkey",
            "musicbee",
            "media center",
            "spotify",
        ]
        .get(n.checked_sub(1)?)?;
        return Some(Setting::Value("preferredplayer".into(), id.to_string()));
    }
    Some(match name.as_str() {
        "metergeneral" => Setting::Page("General.ini"),
        "metercolors" => Setting::Page("Colors.ini"),
        "meterplayer" => Setting::Page("Media player.ini"),
        "meterclose" => Setting::Close,
        _ => return None,
    })
}
