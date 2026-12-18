#![windows_subsystem = "windows"]
mod app;
mod audio;
mod engine;
mod expr;
mod flat;
mod frame;
mod graphics;
mod ini;
mod library;
mod media;
mod render;
mod shell;
mod stats;
mod weather;
use std::path::Path;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn preview(input: &Path, output: &Path, seconds: u32) -> Result<(), String> {
    let mut e = engine::Engine::open(input, app::vars())?;
    let mut render = render::Renderer::new(&e.cfg)?;
    if let Some(ms) = e.interval {
        let delay = if seconds == 0 {
            200
        } else {
            ms.min(seconds * 1000)
        };
        let count = if seconds == 0 {
            1
        } else {
            seconds * 1000 / delay
        };
        for _ in 0..count {
            std::thread::sleep(std::time::Duration::from_millis(delay as u64));
            e.update();
        }
    }
    render.paint(&e, 1.)?;
    for issue in e.issues().chain(&render.missing) {
        eprintln!("{issue}")
    }
    render.surface.save(output)
}
fn run() -> Result<(), String> {
    unsafe {
        SetProcessDPIAware();
    }
    let _com = audio::Apartment::enter().map_err(|e| e.to_string())?;
    let _gdiplus = graphics::GdiPlus::start()?;
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "--preview") {
        if !(3..=4).contains(&args.len()) {
            return Err("rwidget --preview skin.ini preview.png [seconds]".into());
        }
        let seconds = args
            .get(3)
            .map(|s| {
                s.to_string_lossy()
                    .parse::<u32>()
                    .map_err(|e| e.to_string())
            })
            .transpose()?
            .unwrap_or_default()
            .min(120);
        return preview(Path::new(&args[1]), Path::new(&args[2]), seconds);
    }
    if args.first().is_some_and(|s| s == "--flat-preview") && args.len() >= 3 {
        return flat::preview(
            Path::new(&args[1]),
            Path::new(&args[2]),
            if args.get(3).is_some_and(|s| s == "strip") {
                flat::Layout::Strip
            } else {
                flat::Layout::Classic
            },
        );
    }
    if args.first().is_some_and(|s| s == "--import") && args.len() == 3 {
        let folder = std::path::absolute(&args[2]).map_err(|e| e.to_string())?;
        let lib = library::Library::open(Some(folder)).map_err(|e| e.to_string())?;
        let dir = lib.import(Path::new(&args[1]))?;
        eprintln!(
            "{} skins · {}",
            library::discover(&dir).len(),
            dir.display()
        );
        return Ok(());
    }
    let smoke = args.first().is_some_and(|s| s == "--smoke-test");
    app::run(
        args.into_iter().map(std::path::PathBuf::from).collect(),
        smoke,
    )
}
fn main() {
    if let Err(msg) = run() {
        eprintln!("{msg}");
        if !std::env::args_os().any(|s| {
            s == "--preview" || s == "--smoke-test" || s == "--flat-preview" || s == "--import"
        }) {
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    wide(&msg).as_ptr(),
                    wide("RWidget").as_ptr(),
                    MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
}
