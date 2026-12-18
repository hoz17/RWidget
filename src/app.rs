use crate::{
    engine::Engine,
    flat::{self, Layout},
    ini::{self, Vars},
    library::{self, Library, Position},
    render::Renderer,
    shell::{self, Event, Menu, Tray, Window},
    weather,
};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    UI::{
        Controls::WM_MOUSELEAVE,
        HiDpi::GetDpiForSystem,
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_F5},
        WindowsAndMessaging::*,
    },
};

struct Drag {
    start: POINT,
    x: i32,
    y: i32,
    moved: bool,
}
struct Widget {
    tips: shell::Tooltips,
    window: Window,
    pos: Position,
    engine: Engine,
    renderer: Renderer,
    drag: Option<Drag>,
    paused: bool,
    hidden: bool,
    failed_reload: bool,
    setting: Option<flat::Setting>,
}
pub(crate) fn vars() -> Vars {
    let work = shell::work_area(0, 0, 1, 1);
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let mut vars = Vars::new();
    for (key, n) in [
        ("screenareawidth", w),
        ("screenareaheight", h),
        ("screenareax", 0),
        ("screenareay", 0),
        ("workareawidth", work.right - work.left),
        ("workareaheight", work.bottom - work.top),
        ("workareax", work.left),
        ("workareay", work.top),
    ] {
        vars.insert(key.into(), n.to_string());
    }
    vars
}
fn scale(zoom: i32) -> f32 {
    (unsafe { GetDpiForSystem() } as f32 / 96.).max(1.) * zoom as f32 / 100.
}
impl Widget {
    fn open(mut pos: Position, initial: bool, offset: i32) -> Result<Self, String> {
        let engine = Engine::open(&pos.file, vars())?;
        pos.file = engine.cfg.file.clone();
        if initial
            && engine.cfg.root.ends_with(flat::DIR)
            && pos.file.parent().is_some_and(|p| p.ends_with("Filler"))
        {
            pos.z = -1;
            pos.through = true;
        }
        let mut renderer = Renderer::new(&engine.cfg)?;
        if initial && flat::is_settings(&engine.cfg) {
            let m = shell::work_area(0, 0, 1, 1);
            pos.zoom = pos
                .zoom
                .min(((m.bottom - m.top - 45) as f32 * 100. / (630. * scale(100))) as i32)
                .max(25)
        }
        renderer.paint(&engine, scale(pos.zoom))?;
        let window = Window::create(Some(&format!("RWidget · {}", library::name(&pos.file))))?;
        if initial {
            let work = shell::work_area(0, 0, 1, 1);
            pos.x = work.right - renderer.surface.width - 28 - offset;
            pos.y = work.top + 28 + offset;
        }
        let mut tips = shell::Tooltips::new(window.0);
        tips.sync(std::mem::take(&mut renderer.tips));
        let mut item = Self {
            tips,
            window,
            pos,
            engine,
            renderer,
            drag: None,
            paused: false,
            hidden: false,
            failed_reload: false,
            setting: None,
        };
        item.place(false);
        item.present()?;
        item.window.show(true);
        item.apply();
        Ok(item)
    }
    fn animated(&self) -> bool {
        !self.paused && !self.hidden && self.engine.interval == Some(crate::frame::FAST_MS)
    }
    fn apply(&mut self) {
        if self.paused || self.hidden {
            self.engine.suspend()
        }
        self.window.settings(self.pos.z, self.pos.through);
        self.window
            .timer(if self.paused || self.hidden || self.animated() {
                None
            } else {
                self.engine.interval
            });
    }
    fn place(&mut self, snap: bool) {
        let (w, h) = (self.renderer.surface.width, self.renderer.surface.height);
        let m = shell::work_area(self.pos.x, self.pos.y, w, h);
        fn limit(n: i32, start: i32, end: i32, snap: bool) -> i32 {
            if snap && n < start + 12 {
                start
            } else if snap && n > end - 12 {
                end.max(start)
            } else {
                n.clamp(start, end.max(start))
            }
        }
        self.pos.x = limit(self.pos.x, m.left, m.right - w, snap);
        self.pos.y = limit(self.pos.y, m.top, m.bottom - h, snap);
    }
    fn present(&self) -> Result<(), String> {
        self.renderer
            .surface
            .show(self.window.0, self.pos.x, self.pos.y, self.pos.alpha)
    }
    fn draw(&mut self) -> Result<(), String> {
        self.renderer.paint(&self.engine, scale(self.pos.zoom))?;
        self.tips.sync(std::mem::take(&mut self.renderer.tips));
        self.present()
    }
    fn reload(&mut self) -> Result<(), String> {
        let engine = Engine::open(&self.pos.file, vars())?;
        let mut renderer = Renderer::new(&engine.cfg)?;
        renderer.paint(&engine, scale(self.pos.zoom))?;
        self.engine = engine;
        self.tips.sync(std::mem::take(&mut renderer.tips));
        self.renderer = renderer;
        self.failed_reload = false;
        self.place(false);
        self.apply();
        self.present()
    }
    fn info(&self) -> String {
        let mut lines = vec![self.pos.file.display().to_string()];
        if self.engine.weather_active() {
            lines.push(format!(
                "{} · Dữ liệu từ Open-Meteo (CC BY 4.0)\nhttps://open-meteo.com/",
                weather::label()
            ));
        }
        if let Some(meta) = self.engine.cfg.section("metadata") {
            for key in ["author", "version", "information"] {
                if !meta.get(key).is_empty() {
                    lines.push(meta.get(key).replace('|', "\n"))
                }
            }
        }
        lines.push(format!(
            "\n{} measure  ·  {} × {} px",
            self.engine.data.len(),
            self.renderer.surface.width,
            self.renderer.surface.height
        ));
        let issues = self
            .engine
            .issues()
            .chain(&self.renderer.missing)
            .take(16)
            .cloned()
            .collect::<Vec<_>>();
        if !issues.is_empty() {
            lines.push(format!("\nGiới hạn tương thích\n{}", issues.join("\n")))
        }
        lines.join("\n")
    }
    fn hover(&mut self, name: &str) -> Result<(), String> {
        if self.renderer.hover == name {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.renderer.hover, name.to_string());
        for (target, key) in [
            (&old, "mouseleaveaction"),
            (&self.renderer.hover, "mouseoveraction"),
        ] {
            let cmd = self
                .engine
                .cfg
                .section(&target.to_lowercase())
                .map(|s| s.get(key).to_string())
                .unwrap_or_default();
            if !cmd.is_empty() {
                self.engine.action(&cmd);
            }
        }
        self.draw()
    }
    fn mouse(&mut self, msg: u32, w: usize, l: isize) -> Result<bool, String> {
        let h = self.window.0;
        let pos = shell::cursor();
        let factor = self.renderer.factor;
        let (x, y) = if msg == WM_MOUSEWHEEL {
            (
                (pos.x - self.pos.x) as f32 / factor,
                (pos.y - self.pos.y) as f32 / factor,
            )
        } else {
            (
                (l as i16) as f32 / factor,
                ((l >> 16) as i16) as f32 / factor,
            )
        };
        match msg {
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(h);
                }
                self.drag = Some(Drag {
                    start: pos,
                    x: self.pos.x,
                    y: self.pos.y,
                    moved: false,
                });
            }
            WM_MOUSEMOVE => {
                if let Some(drag) = &mut self.drag {
                    if self.pos.locked {
                        return Ok(false);
                    }
                    let (dx, dy) = (pos.x - drag.start.x, pos.y - drag.start.y);
                    if drag.moved || dx.abs() + dy.abs() >= 4 {
                        drag.moved = true;
                        self.pos.x = drag.x + dx;
                        self.pos.y = drag.y + dy;
                        self.place(true);
                        unsafe {
                            SetWindowPos(
                                h,
                                std::ptr::null_mut(),
                                self.pos.x,
                                self.pos.y,
                                0,
                                0,
                                SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                    }
                    return Ok(false);
                }
                shell::track(h);
                let target = self
                    .renderer
                    .hit(x, y)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                self.hover(&target)?;
                return Ok(false);
            }
            WM_MOUSELEAVE => {
                self.hover("")?;
                return Ok(false);
            }
            WM_CAPTURECHANGED => return Ok(self.drag.take().is_some_and(|d| d.moved)),
            WM_LBUTTONUP => {
                let dragged = self.drag.take().is_some_and(|d| d.moved);
                unsafe {
                    ReleaseCapture();
                }
                if dragged {
                    return Ok(true);
                }
            }
            _ => {}
        }
        let key = match msg {
            WM_RBUTTONUP => "rightmouseupaction",
            WM_LBUTTONUP => "leftmouseupaction",
            WM_LBUTTONDOWN => "leftmousedownaction",
            WM_LBUTTONDBLCLK => "leftmousedoubleclickaction",
            WM_MBUTTONUP => "middlemouseupaction",
            WM_MOUSEWHEEL if (w >> 16) as i16 > 0 => "mousescrollupaction",
            WM_MOUSEWHEEL => "mousescrolldownaction",
            _ => return Ok(false),
        };
        if let Some(s) = self.renderer.hit(x, y) {
            if msg == WM_LBUTTONUP && flat::is_settings(&self.engine.cfg) {
                self.setting = flat::setting(&self.engine.cfg, &s.name);
                if self.setting.is_some() {
                    return Ok(false);
                }
            }
            let mut cmd = s.get(key);
            if cmd.is_empty() && msg == WM_LBUTTONUP {
                cmd = s.get("buttoncommand")
            }
            if !cmd.is_empty() {
                if msg == WM_LBUTTONUP && flat::click(h, cmd)? {
                    return Ok(false);
                }
                if self.engine.pointer_action(cmd)? {
                    self.reload()?
                } else {
                    self.draw()?
                }
            }
        }
        Ok(false)
    }
}

enum Command {
    Open,
    Flat(PathBuf, Layout),
    Wallpaper(PathBuf),
    ResetSettings,
    City(usize),
    File(PathBuf),
    Folder,
    ReloadAll,
    ToggleAll,
    PauseAll,
    Save(u8),
    Load(u8),
    Startup,
    About,
    Quit,
    Skin(usize, Control),
}
enum Control {
    Reload,
    Edit,
    Folder,
    Info,
    Unload,
    Toggle,
    Lock,
    Through,
    Pause,
    Zoom(i32),
    Alpha(u8),
    Order(i32),
    Reset,
}
#[derive(Default)]
struct Commands(Vec<Command>);
impl Commands {
    fn add(&mut self, menu: &Menu, name: &str, cmd: Command, on: bool) {
        self.0.push(cmd);
        menu.check(self.0.len(), name, on);
    }
    fn select(mut self, menu: &Menu, h: HWND) -> Option<Command> {
        let id = menu.popup(h);
        if id == 0 || id > self.0.len() {
            None
        } else {
            Some(self.0.swap_remove(id - 1))
        }
    }
    fn files(&mut self, menu: &Menu, root: &Path, widgets: &[Widget]) {
        let files = library::discover(root);
        if files.is_empty() {
            menu.title("Chưa có skin")
        }
        for path in files {
            let title = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .with_extension("")
                .display()
                .to_string();
            let on = widgets.iter().any(|w| w.pos.file == path);
            self.add(menu, &title, Command::File(path), on);
        }
    }
    fn widget(&mut self, menu: &Menu, i: usize, w: &Widget) {
        use Control::*;
        let mut add =
            |m: &Menu, title: &str, control, on| self.add(m, title, Command::Skin(i, control), on);
        menu.title(&format!("{}  ·  RWidget", library::name(&w.pos.file)));
        add(menu, "Hiện widget", Toggle, !w.hidden);
        add(menu, "Tạm dừng cập nhật", Pause, w.paused);
        add(menu, "Khóa vị trí", Lock, w.pos.locked);
        add(menu, "Xuyên chuột", Through, w.pos.through);
        let order = Menu::new();
        for (n, label) in [
            (1, "Luôn trên cùng"),
            (0, "Bình thường"),
            (-1, "Dưới các cửa sổ"),
        ] {
            add(&order, label, Order(n), w.pos.z == n)
        }
        menu.sub("Thứ tự cửa sổ", order);
        let size = Menu::new();
        for zoom in [50, 75, 90, 100, 110, 125, 150, 175, 200] {
            add(&size, &format!("{zoom}%"), Zoom(zoom), zoom == w.pos.zoom)
        }
        menu.sub("Kích thước", size);
        let alpha = Menu::new();
        for percent in [100, 90, 80, 65, 50, 35, 20] {
            let a = (percent * 255 / 100) as u8;
            add(&alpha, &format!("{percent}%"), Alpha(a), w.pos.alpha == a)
        }
        menu.sub("Độ đậm", alpha);
        add(menu, "Đưa về màn hình chính", Reset, false);
        menu.sep();
        add(menu, "Tải lại skin", Reload, false);
        add(menu, "Sửa file .ini", Edit, false);
        add(menu, "Mở thư mục chứa skin", Folder, false);
        add(menu, "Thông tin và tương thích", Info, false);
        add(menu, "Đóng skin", Unload, false);
    }
}

struct App {
    frames: crate::frame::Clock,
    widgets: Vec<Widget>,
    lib: Library,
    tray: Tray,
    host: Window,
    quit: bool,
}
impl App {
    fn add(&mut self, pos: Position, initial: bool) -> Result<(), String> {
        if let Some(w) = self.widgets.iter_mut().find(|w| {
            w.pos
                .file
                .as_os_str()
                .eq_ignore_ascii_case(pos.file.as_os_str())
        }) {
            w.hidden = false;
            w.window.show(true);
            w.apply();
            return w.reload();
        }
        if self.widgets.len() >= 64 {
            return Err("Đã mở 64 skin".into());
        }
        let offset = (self.widgets.len() % 9) as i32 * 38;
        let mut widget = Widget::open(pos, initial, offset)?;
        if initial {
            // Place new skins down the right edge, then move to the next column.
            let (w, h) = (
                widget.renderer.surface.width,
                widget.renderer.surface.height,
            );
            let m = shell::work_area(0, 0, 1, 1);
            let (mut right, mut top) = (m.right - 24, m.top + 24);
            for _ in 0..=self.widgets.len() {
                let hit = self
                    .widgets
                    .iter()
                    .filter(|other| !other.hidden)
                    .find(|other| {
                        let p = &other.pos;
                        p.x < right + 8
                            && p.x + other.renderer.surface.width > right - w - 8
                            && p.y < top + h + 8
                            && p.y + other.renderer.surface.height > top - 8
                    });
                let Some(hit) = hit else {
                    widget.pos.x = right - w;
                    widget.pos.y = top;
                    break;
                };
                top = hit.pos.y + hit.renderer.surface.height + 14;
                if top + h > m.bottom {
                    right = hit.pos.x - 14;
                    top = m.top + 24;
                    if right - w < m.left {
                        break;
                    }
                }
            }
            widget.place(false);
            widget.present()?;
        }
        self.widgets.push(widget);
        Ok(())
    }
    fn flat(&mut self, root: &Path, layout: Layout) -> Result<(), String> {
        let list = flat::positions(root, shell::work_area(0, 0, 1, 1), scale(100), layout);
        let mut widgets = Vec::new();
        for pos in list {
            widgets.push(Widget::open(pos, false, 0)?)
        }
        if !self.widgets.is_empty() {
            self.save(library::PREVIOUS_LAYOUT)?;
        }
        self.widgets = widgets;
        self.save(0)
    }
    fn open(&mut self, file: PathBuf) -> Result<(), String> {
        if library::ext(&file, "rmskin") {
            let dir = self.lib.import(&file)?;
            if let Some(root) = flat::locate(&dir) {
                return self.flat(&root, Layout::Classic);
            }
            let mut commands = Commands::default();
            let menu = Menu::new();
            menu.title("Đã nhập gói · Chọn skin để mở");
            commands.files(&menu, &dir, &self.widgets);
            if let Some(Command::File(path)) = commands.select(&menu, self.host.0) {
                self.open(path)?
            }
            return Ok(());
        }
        if !library::ext(&file, "ini") {
            return Err("RWidget mở file .ini hoặc .rmskin".into());
        }
        let file = ini::canonical(&file)
            .ok_or_else(|| format!("Không đọc được tệp cục bộ {}", file.display()))?;
        if file
            .parent()
            .is_some_and(|p| p.ends_with("Settings visualizer"))
        {
            if let Some(w) = self
                .widgets
                .iter_mut()
                .find(|w| flat::is_settings(&w.engine.cfg) && w.pos.file.parent() == file.parent())
            {
                let mut pos = w.pos.clone();
                pos.file = file;
                *w = Widget::open(pos, false, 0)?;
                return Ok(());
            }
        }
        self.add(Position::new(file, 0, 0), true)
    }
    fn save(&self, id: u8) -> Result<(), String> {
        self.lib
            .save(id, self.widgets.iter().map(|w| &w.pos))
            .map_err(|e| e.to_string())
    }
    fn restore(&mut self, id: u8) -> Result<(), String> {
        let positions = self.lib.read(id).map_err(|e| e.to_string())?;
        let mut widgets = Vec::new();
        let mut errors = Vec::new();
        for pos in positions {
            match Widget::open(pos, false, 0) {
                Ok(widget) => widgets.push(widget),
                Err(e) => errors.push(e),
            }
        }
        if !widgets.is_empty() || errors.is_empty() {
            self.widgets = widgets
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        Ok(())
    }
    fn menu(&mut self, index: Option<usize>) -> Result<(), String> {
        use Command::*;
        let mut cmds = Commands::default();
        let menu = Menu::new();
        if let Some(i) = index {
            cmds.widget(&menu, i, &self.widgets[i]);
            menu.sep()
        } else {
            menu.title("RWidget   ·   Quản lý desktop")
        }
        cmds.add(&menu, "Mở skin .ini hoặc .rmskin…", Open, false);
        if let Some(root) = flat::installed(&self.lib) {
            let fb = Menu::new();
            cmds.add(
                &fb,
                "Đồng hồ ở giữa",
                Flat(root.clone(), Layout::Classic),
                false,
            );
            cmds.add(
                &fb,
                "Thanh ngang và ổ C",
                Flat(root.clone(), Layout::Strip),
                false,
            );
            cmds.add(
                &fb,
                "Cài đặt phổ nhạc…",
                File(root.join("Settings visualizer/General.ini")),
                false,
            );
            cmds.add(
                &fb,
                "Màu cột phổ nhạc…",
                File(root.join("Settings visualizer/Colors.ini")),
                false,
            );
            cmds.add(&fb, "Đặt lại tùy chỉnh phổ nhạc", ResetSettings, false);
            let cities = Menu::new();
            for (i, (name, _, _)) in weather::CITIES.iter().enumerate() {
                cmds.add(&cities, name, City(i), weather::city() == i)
            }
            fb.sub("Thời tiết · Open-Meteo", cities);
            cmds.add(
                &fb,
                "Mở tên bài hát",
                File(root.join("Music title/Music titles.ini")),
                false,
            );
            cmds.add(&fb, "Đặt hình nền Windows…", Wallpaper(root.clone()), false);
            menu.sub("Flat Blue", fb);
        }
        let lib = Menu::new();
        cmds.files(&lib, &self.lib.skins, &self.widgets);
        menu.sub("Thư viện skin", lib);
        if let Some(root) = &self.lib.rain {
            let rain = Menu::new();
            cmds.files(&rain, root, &self.widgets);
            menu.sub("Skin Rainmeter đã cài", rain)
        }
        cmds.add(&menu, "Mở thư mục thư viện", Folder, false);
        let active = Menu::new();
        if self.widgets.is_empty() {
            active.title("Chưa mở skin nào")
        }
        for (i, w) in self.widgets.iter().enumerate() {
            let sub = Menu::new();
            cmds.widget(&sub, i, w);
            active.sub(
                &format!(
                    "{}{}",
                    library::name(&w.pos.file),
                    if w.hidden { "  (ẩn)" } else { "" }
                ),
                sub,
            )
        }
        menu.sub("Skin đang mở", active);
        let layouts = Menu::new();
        if self.lib.layout(library::PREVIOUS_LAYOUT).is_file() {
            cmds.add(
                &layouts,
                "Mở bố cục trước khi đổi Flat Blue",
                Load(library::PREVIOUS_LAYOUT),
                false,
            );
            layouts.sep();
        }
        for i in 1..=3 {
            if self.lib.layout(i).is_file() {
                cmds.add(&layouts, &format!("Mở bố cục {i}"), Load(i), false)
            }
            cmds.add(&layouts, &format!("Lưu vào bố cục {i}"), Save(i), false);
            if i != 3 {
                layouts.sep()
            }
        }
        menu.sub("Bố cục", layouts);
        menu.sep();
        cmds.add(&menu, "Tải lại tất cả", ReloadAll, false);
        cmds.add(
            &menu,
            if self.widgets.iter().any(|w| !w.hidden) {
                "Ẩn tất cả"
            } else {
                "Hiện tất cả"
            },
            ToggleAll,
            false,
        );
        cmds.add(
            &menu,
            if self.widgets.iter().any(|w| !w.paused) {
                "Tạm dừng tất cả"
            } else {
                "Tiếp tục tất cả"
            },
            PauseAll,
            false,
        );
        cmds.add(&menu, "Khởi động cùng Windows", Startup, shell::startup());
        menu.sep();
        cmds.add(&menu, "Hướng dẫn", About, false);
        cmds.add(&menu, "Thoát RWidget", Quit, false);
        if let Some(cmd) = cmds.select(&menu, self.host.0) {
            self.command(cmd)?;
            self.save(0)?
        }
        Ok(())
    }
    fn command(&mut self, cmd: Command) -> Result<(), String> {
        use Command::*;
        match cmd {
            Open => {
                if let Some(p) = shell::choose(self.host.0, &self.lib.skins) {
                    self.open(p)?
                }
            }
            ResetSettings => self.preferences(None)?,
            Flat(root, layout) => self.flat(&root, layout)?,
            Wallpaper(root) => flat::wallpaper(self.host.0, &root)?,
            City(i) => {
                std::fs::write(self.lib.root.join("city.txt"), i.to_string())
                    .map_err(|e| e.to_string())?;
                weather::set_city(i);
                for w in &mut self.widgets {
                    if w.engine.weather_active() {
                        w.engine.update();
                        w.draw()?
                    }
                }
            }
            File(p) => self.open(p)?,
            Folder => shell::folder(&self.lib.skins)?,
            Save(i) => self.save(i)?,
            Load(i) => self.restore(i)?,
            Startup => shell::toggle_startup()?,
            ReloadAll => {
                let mut errors = vec![];
                for w in &mut self.widgets {
                    if let Err(e) = w.reload() {
                        errors.push(e)
                    }
                }
                if !errors.is_empty() {
                    return Err(errors.join("\n"));
                }
            }
            ToggleAll => {
                let hide = self.widgets.iter().any(|w| !w.hidden);
                for w in &mut self.widgets {
                    w.hidden = hide;
                    w.window.show(!hide);
                    w.apply();
                }
            }
            PauseAll => {
                let pause = self.widgets.iter().any(|w| !w.paused);
                for w in &mut self.widgets {
                    w.paused = pause;
                    w.apply();
                }
            }
            About => shell::alert(self.host.0, include_str!("help.txt")),
            Quit => self.quit = true,
            Skin(i, control) => {
                let w = &mut self.widgets[i];
                match control {
                    Control::Unload => {
                        self.widgets.remove(i);
                        return Ok(());
                    }
                    Control::Reload => return w.reload(),
                    Control::Edit => return shell::edit(&w.pos.file),
                    Control::Folder => return shell::folder(w.pos.file.parent().unwrap()),
                    Control::Info => {
                        shell::alert(self.host.0, &w.info());
                        return Ok(());
                    }
                    Control::Toggle => {
                        w.hidden = !w.hidden;
                        w.window.show(!w.hidden)
                    }
                    Control::Pause => w.paused = !w.paused,
                    Control::Lock => w.pos.locked = !w.pos.locked,
                    Control::Through => w.pos.through = !w.pos.through,
                    Control::Zoom(n) => {
                        let prev = w.pos.zoom;
                        w.pos.zoom = n;
                        if let Err(e) = w.draw() {
                            w.pos.zoom = prev;
                            w.draw()?;
                            return Err(e);
                        }
                    }
                    Control::Alpha(a) => w.pos.alpha = a,
                    Control::Order(z) => w.pos.z = z,
                    Control::Reset => {
                        w.pos.x = 30;
                        w.pos.y = 30;
                        w.pos.through = false;
                        w.hidden = false;
                        w.window.show(true)
                    }
                }
                w.place(false);
                w.apply();
                w.present()?
            }
        }
        Ok(())
    }
    fn preferences(&mut self, change: Option<(String, String)>) -> Result<(), String> {
        flat::store(&self.lib, change)?;
        for widget in &mut self.widgets {
            let root = &widget.engine.cfg.root;
            if !root.ends_with(flat::DIR) {
                continue;
            }
            let is_graph = widget.pos.file.starts_with(root.join("Visualizer"));
            if !is_graph
                && !flat::is_settings(&widget.engine.cfg)
                && !widget.pos.file.starts_with(root.join("Music title"))
            {
                continue;
            }
            let center = widget.pos.x + widget.renderer.surface.width / 2;
            let bottom = widget.pos.y + widget.renderer.surface.height;
            widget.reload()?;
            if is_graph {
                widget.pos.x = center - widget.renderer.surface.width / 2;
                widget.pos.y = bottom - widget.renderer.surface.height;
                widget.place(false);
                widget.present()?;
            }
        }
        self.save(0)
    }
    fn change_setting(&mut self, i: usize, setting: flat::Setting) -> Result<(), String> {
        use flat::Setting::*;
        match setting {
            Close => {
                self.widgets.remove(i);
            }
            Page(file) => {
                let mut pos = self.widgets[i].pos.clone();
                pos.file.set_file_name(file);
                self.widgets[i] = Widget::open(pos, false, 0)?;
            }
            Number(key, current) => {
                if let Some(v) = shell::number_input(self.host.0, &current) {
                    self.preferences(Some((key, v)))?;
                }
            }
            Value(key, value) => self.preferences(Some((key, value)))?,
        }
        self.save(0)
    }
    fn event(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::Exit => self.quit = true,
            Event::Menu => self.menu(None)?,
            Event::Open(path) => {
                self.open(path)?;
                self.save(0)?
            }
            Event::RestoreTray => {
                self.tray.add();
            }
            Event::Display => {
                for w in &mut self.widgets {
                    w.place(false);
                    w.present()?
                }
            }
            Event::Input(h, msg, wp, lp) => {
                if h == self.host.0 {
                    if msg == WM_CLOSE {
                        self.quit = true
                    }
                    if msg == WM_TIMER {
                        for w in &mut self.widgets {
                            if w.failed_reload || w.paused {
                                continue;
                            }
                            if w.engine
                                .cfg
                                .sources
                                .iter()
                                .any(|(p, t)| *t != ini::mtime(p))
                            {
                                if let Err(e) = w.reload() {
                                    w.failed_reload = true;
                                    return Err(format!(
                                        "Giữ bản cũ. Hãy sửa file rồi tải lại.\n{e}"
                                    ));
                                }
                            }
                        }
                    }
                    return Ok(());
                }
                let Some(i) = self.widgets.iter().position(|w| w.window.0 == h) else {
                    return Ok(());
                };
                let w = &mut self.widgets[i];
                match msg {
                    WM_TIMER if !w.paused && !w.hidden => {
                        if !w.engine.update() {
                            return Ok(());
                        }
                        if let Err(e) = w.draw() {
                            w.paused = true;
                            w.apply();
                            return Err(e);
                        }
                    }
                    WM_RBUTTONUP => {
                        let factor = w.renderer.factor;
                        let x = (lp as i16) as f32 / factor;
                        let y = ((lp >> 16) as i16) as f32 / factor;
                        let has_action = w
                            .renderer
                            .hit(x, y)
                            .is_some_and(|s| !s.get("rightmouseupaction").is_empty());
                        if has_action && wp & 4 == 0 {
                            w.mouse(msg, wp, lp)?;
                        } else {
                            self.menu(Some(i))?
                        }
                    }
                    WM_CLOSE => {
                        self.widgets.remove(i);
                        self.save(0)?;
                    }
                    WM_KEYDOWN if wp == VK_F5 as usize => w.reload()?,
                    WM_TIMER => {}
                    _ => {
                        let changed = w.mouse(msg, wp, lp)?;
                        if let Some(setting) = w.setting.take() {
                            self.change_setting(i, setting)?
                        } else if changed {
                            self.save(0)?
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn smoke_flat(&mut self, archive: &Path) -> Result<(), String> {
        let folder = self.lib.import(archive)?;
        let root = flat::locate(&folder).ok_or("Flat Blue not found")?;
        let files = library::discover(&root);
        if files.len() != 31 {
            return Err(format!("Expected 31 skins, got {}", files.len()));
        }
        for path in &files {
            let mut e = Engine::open(path, vars())?;
            let mut r = Renderer::new(&e.cfg)?;
            e.update();
            r.paint(&e, 1.)?;
            if !r.missing.is_empty() {
                return Err(format!("{}: {:?}", path.display(), r.missing));
            }
            if path.ends_with("Power/Power.ini") {
                let action = e
                    .cfg
                    .section("sleep")
                    .unwrap()
                    .get("mouseoveraction")
                    .to_string();
                e.action(&action);
                if e.cfg.section("sleeptext").unwrap().yes("hidden") {
                    return Err("hover failed".into());
                }
            }
        }
        self.flat(&root, Layout::Strip)?;
        if self.widgets.len() != 14 {
            return Err("strip failed".into());
        }
        self.flat(&root, Layout::Classic)?;
        if self.widgets.len() != 12 {
            return Err("classic failed".into());
        }
        let previous = self
            .lib
            .read(library::PREVIOUS_LAYOUT)
            .map_err(|e| e.to_string())?;
        if previous.len() != 14
            || !previous[0].through
            || previous.iter().any(|p| !p.file.is_file())
        {
            return Err("previous layout backup failed".into());
        }
        self.open(root.join("Settings visualizer/General.ini"))?;
        let last = self.widgets.len() - 1;
        // Probe the rendered controls at the centers of their visible labels.
        // Reading only the INIs would miss off-screen or obscured controls.
        fn control(w: &Widget, x: f32, y: f32) -> Result<flat::Setting, String> {
            w.renderer
                .hit(x, y)
                .and_then(|s| flat::setting(&w.engine.cfg, &s.name))
                .ok_or_else(|| format!("missing control at {x}, {y} in {}", w.pos.file.display()))
        }
        let controls = [28., 68., 162., 214., 306., 345., 381., 421., 520.];
        for y in controls {
            if !matches!(
                control(&self.widgets[last], 645., y)?,
                flat::Setting::Number(..)
            ) {
                return Err(format!("numeric control at {y} failed"));
            }
        }
        let controls = controls.len();
        self.change_setting(last, control(&self.widgets[last], 42., 54.)?)?;
        for n in 0..10 {
            let x = 232. + (n % 3) as f32 * 155.;
            let y = 130. + (n / 3) as f32 * 81.;
            if !matches!(control(&self.widgets[last], x, y)?, flat::Setting::Value(k, _) if k == "preferredplayer")
            {
                return Err(format!("player button {n} failed"));
            }
        }
        self.change_setting(last, control(&self.widgets[last], 42., 79.)?)?;
        let mut choices = 0;
        for n in 0..19 {
            let x = 180. + (n % 8) as f32 * 50.;
            let y = 73. + (n / 8) as f32 * 47.;
            if !matches!(control(&self.widgets[last], x, y)?, flat::Setting::Value(k, _) if k == "color")
            {
                return Err(format!("color swatch {n} failed"));
            }
            choices += 1;
        }
        let choice = control(&self.widgets[last], 230., 73.)?;
        self.change_setting(last, choice)?;
        self.preferences(Some(("barcount".into(), "48".into())))?;
        let graph = &self.widgets[0].engine.cfg;
        let count = graph
            .sections
            .iter()
            .filter(|s| s.get("meter").eq_ignore_ascii_case("bar"))
            .count();
        if count != 48
            || graph
                .section("meterbar0")
                .is_none_or(|s| s.resolved(&graph.vars).get("barcolor") != "23,165,139")
        {
            return Err(format!(
                "spectrum preferences failed: {count} bars, color {:?}",
                graph
                    .section("meterbar0")
                    .map(|s| s.resolved(&graph.vars).get("barcolor").to_owned())
            ));
        }
        flat::read_settings(&self.lib);
        self.restore(0)?;
        if self.widgets[0]
            .engine
            .cfg
            .vars
            .get("barcount")
            .map(String::as_str)
            != Some("48")
        {
            return Err("saved bar count failed".into());
        }
        self.change_setting(last, control(&self.widgets[last], 37., 120.)?)?;
        self.preferences(None)?;
        let start = Instant::now();
        while start.elapsed().as_secs() < 4 && !self.quit {
            if !self.pump() {
                break;
            }
            while let Some(ev) = shell::next_event() {
                self.event(ev)?
            }
        }
        for widget in &self.widgets {
            if widget.engine.weather_active()
                && widget
                    .engine
                    .value("mweathertemp")
                    .and_then(|v| v.text.as_deref())
                    .unwrap_or("--")
                    == "--"
            {
                return Err(format!(
                    "Hanoi weather failed: {:?}",
                    widget.engine.issues().collect::<Vec<_>>()
                ));
            }
            if widget.engine.device_error.is_some() {
                return Err("volume device unavailable".into());
            }
        }
        let spectrum = &self.widgets[0].engine;
        eprintln!("{} INIs, 2 layouts, {controls} numeric settings, {choices} colors, 10 player controls, {} visualizer updates in 4s",files.len(),spectrum.tick);
        if spectrum.tick < 10 || spectrum.issues().any(|s| !s.contains("Measure=")) {
            return Err(format!(
                "spectrum failed: {:?}",
                spectrum.issues().collect::<Vec<_>>()
            ));
        }
        self.save(0)
    }
    fn smoke(&mut self) -> Result<(), String> {
        let begin = Instant::now();
        self.open(self.lib.skins.join("Pulse/Pulse.ini"))?;
        self.open(self.lib.skins.join("Orbit/Orbit.ini"))?;
        self.command(Command::Skin(0, Control::Through))?;
        self.command(Command::Skin(0, Control::Through))?;
        let factor = scale(100);
        let xy = ((70. * factor) as isize) << 16 | (60. * factor) as isize;
        let clock = &mut self.widgets[0];
        for hidden in [true, false] {
            clock.mouse(WM_LBUTTONUP, 0, xy)?;
            if !clock
                .engine
                .cfg
                .section("clock")
                .is_some_and(|s| s.yes("hidden") == hidden)
            {
                return Err("clock click failed".into());
            }
        }
        self.command(Command::Skin(0, Control::Zoom(75)))?;
        self.command(Command::Skin(1, Control::Alpha(200)))?;
        self.command(Command::Save(1))?;
        self.command(Command::Skin(0, Control::Unload))?;
        self.command(Command::Load(1))?;
        if self.widgets.len() != 2 || self.widgets[0].pos.zoom != 75 {
            return Err("restore failed".into());
        }
        self.command(Command::ToggleAll)?;
        self.command(Command::ToggleAll)?;
        self.command(Command::ReloadAll)?;
        while !self.quit
            && !self.widgets.is_empty()
            && self.widgets[0].engine.tick < 2
            && begin.elapsed().as_secs() < 5
        {
            if !self.pump() {
                break;
            }
            while let Some(ev) = shell::next_event() {
                self.event(ev)?
            }
        }
        if self.widgets.is_empty() || self.widgets[0].engine.tick < 2 {
            return Err("timer failed".into());
        }
        self.save(0)?;
        Ok(())
    }
    fn pump(&mut self) -> bool {
        let animated = self.widgets.iter().any(Widget::animated);
        if animated {
            if self.frames.wait() {
                for w in self.widgets.iter().filter(|w| w.animated()) {
                    shell::enqueue(Event::Input(w.window.0, WM_TIMER, 0, 0));
                }
            }
        } else {
            self.frames.reset();
        }
        unsafe {
            let mut msg = std::mem::zeroed();
            if animated {
                if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) == 0 {
                    return true;
                }
                if msg.message == WM_QUIT {
                    return false;
                }
            } else if GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) <= 0 {
                return false;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            true
        }
    }
}
pub fn run(paths: Vec<PathBuf>, smoke: bool) -> Result<(), String> {
    if !smoke && shell::forward(&paths)? {
        return Ok(());
    }
    shell::register()?;
    let temp = smoke.then(|| {
        std::env::current_dir()
            .unwrap()
            .join(format!("target/smoke-{}", std::process::id()))
    });
    let lib = Library::open(temp).map_err(|e| e.to_string())?;
    let city = std::fs::read_to_string(lib.root.join("city.txt"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    weather::set_city(city);
    flat::read_settings(&lib);
    let host = Window::create(if smoke {
        Some("RWidget smoke test")
    } else {
        None
    })?;
    let tray = Tray::new(host.0);
    if !tray.add() {
        return Err("Không tạo được biểu tượng khay hệ thống".into());
    }
    let mut app = App {
        frames: crate::frame::Clock::new(),
        host,
        lib,
        tray,
        widgets: vec![],
        quit: false,
    };
    app.host.timer(Some(1500));
    if smoke {
        if let Some(archive) = paths.get(1) {
            return app.smoke_flat(archive);
        }
        return app.smoke();
    }
    if app.lib.layout(0).is_file() {
        if let Err(e) = app.restore(0) {
            shell::alert(app.host.0, &e)
        }
    } else if paths.is_empty() {
        if let Some(root) = flat::locate(&app.lib.skins) {
            app.flat(&root, Layout::Classic)?
        } else {
            app.open(app.lib.skins.join("Pulse/Pulse.ini"))?
        }
    }
    for path in paths {
        if let Err(e) = app.open(path) {
            shell::alert(app.host.0, &e)
        }
    }
    app.save(0)?;
    if app.widgets.is_empty() {
        app.menu(None)?
    }
    while !app.quit && app.pump() {
        while let Some(ev) = shell::next_event() {
            if let Err(e) = app.event(ev) {
                shell::alert(app.host.0, &e)
            }
            if app.quit {
                break;
            }
        }
    }
    app.save(0)
}
