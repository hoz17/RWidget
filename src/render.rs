use crate::{
    engine::Engine,
    expr::num,
    graphics::{alignment, Area, Canvas, Fonts, Image, Text},
    ini::{Config, Section},
};
use std::collections::HashMap;
use windows_sys::Win32::Graphics::GdiPlus::PointF;

fn color(s: &str, fallback: u32) -> u32 {
    let s = s.trim().trim_start_matches('#');
    if s.contains(',') {
        let mut v = s.split(',').map(|x| num(x, 0.).clamp(0., 255.) as u32);
        if let (Some(r), Some(g), Some(b)) = (v.next(), v.next(), v.next()) {
            return (v.next().unwrap_or(255) << 24) | (r << 16) | (g << 8) | b;
        }
    }
    if let Ok(rgb) = u32::from_str_radix(s, 16) {
        if s.len() == 6 {
            return 0xff000000 | rgb;
        }
        if s.len() == 8 {
            return rgb.rotate_right(8);
        }
    }
    fallback
}
fn coord(s: &str, start: f32, size: f32) -> f32 {
    if let Some(v) = s.strip_suffix('r') {
        start + num(v, 0.)
    } else if let Some(v) = s.strip_suffix('R') {
        start + size + num(v, 0.)
    } else {
        num(s, 0.)
    }
}
fn list<const N: usize>(s: &str) -> [f32; N] {
    let mut out = [0.; N];
    for (x, val) in out.iter_mut().zip(s.split(',')) {
        *x = num(val, 0.)
    }
    out
}
fn pt(x: f32, y: f32) -> PointF {
    PointF { X: x, Y: y }
}
fn shapes(canvas: Option<&Canvas>, s: &Section, area: Area) -> (f32, f32) {
    let (mut w, mut h) = (0f32, 0f32);
    for n in 1..=128 {
        let key = if n == 1 {
            "shape".into()
        } else {
            format!("shape{n}")
        };
        let spec = s.get(&key);
        if spec.is_empty() {
            break;
        }
        let mut parts = spec.split('|').map(str::trim);
        let Some((kind, coords)) = parts.next().and_then(|p| p.split_once(' ')) else {
            continue;
        };
        let [x, y, a, b, rad] = list(coords);
        let mut fill = 0xffffffff;
        let mut stroke = 0xff000000;
        let mut weight = 1.;
        let mut ext = Vec::new();
        for p in parts {
            if let Some(k) = p.to_lowercase().strip_prefix("extend ") {
                ext.extend(s.get(k.trim()).split('|').map(str::trim))
            } else {
                ext.push(p)
            }
        }
        for p in ext {
            if let Some((op, value)) = p.split_once(' ') {
                let v = value.trim();
                let v = if v.get(..6).is_some_and(|x| x.eq_ignore_ascii_case("color ")) {
                    &v[6..]
                } else {
                    v
                };
                match op.to_lowercase().as_str() {
                    "fill" => fill = color(v, fill),
                    "stroke" | "strokecolor" => stroke = color(v, stroke),
                    "strokewidth" => weight = num(v, 1.),
                    _ => {}
                }
            }
        }
        let kind = kind.to_lowercase();
        if kind == "line" {
            if let Some(c) = canvas {
                c.lines(
                    &[pt(area.x + x, area.y + y), pt(area.x + a, area.y + b)],
                    stroke,
                    weight,
                )
            }
            w = w.max(x.max(a) + weight);
            h = h.max(y.max(b) + weight);
            continue;
        }
        let (r, radius) = match kind.as_str() {
            "rectangle" => (Area::new(x, y, a, b), rad),
            "ellipse" => {
                let b = if b == 0. { a } else { b };
                (Area::new(x - a, y - b, a * 2., b * 2.), -1.)
            }
            _ => continue,
        };
        if let Some(c) = canvas {
            c.shape(
                Area {
                    x: r.x + area.x,
                    y: r.y + area.y,
                    ..r
                },
                radius,
                fill,
                stroke,
                weight,
            )
        }
        w = w.max(r.x + r.w + weight / 2.);
        h = h.max(r.y + r.h + weight / 2.);
    }
    (w, h)
}
fn draw_background(c: &Canvas, r: Area, s: &Section) {
    let a = color(s.get("solidcolor"), 0);
    if s.get("solidcolor2").is_empty() {
        c.rect(r, a)
    } else {
        c.gradient(
            r,
            a,
            color(s.get("solidcolor2"), a),
            s.number("gradientangle", 0.),
        )
    }
}
fn background_image(c: &Canvas, r: Area, image: &Image, s: &Section) {
    let [l, t, right, b] = list(s.get("backgroundmargins"));
    let dx = [0., l, r.w - right, r.w];
    let dy = [0., t, r.h - b, r.h];
    let sx = [0., l, image.width - right, image.width];
    let sy = [0., t, image.height - b, image.height];
    for x in 0..3 {
        for y in 0..3 {
            let dest = Area::new(dx[x], dy[y], dx[x + 1] - dx[x], dy[y + 1] - dy[y]);
            let src = Area::new(sx[x], sy[y], sx[x + 1] - sx[x], sy[y + 1] - sy[y]);
            if dest.w > 0. && dest.h > 0. && src.w > 0. && src.h > 0. {
                c.image(image, dest, src, 0xffffffff)
            }
        }
    }
}
fn graph(c: &Canvas, e: &Engine, s: &Section, r: Area, histogram: bool) {
    let count = s.number("linecount", 1.).clamp(1., 16.) as usize;
    for i in 1..=count {
        let suffix = if i == 1 { String::new() } else { i.to_string() };
        let Some(v) = e.value(s.get(&format!("measurename{suffix}"))) else {
            continue;
        };
        let col = if histogram {
            color(s.get("primarycolor"), 0xff60ffc0)
        } else {
            color(s.get(&format!("linecolor{suffix}")), 0xffffffff)
        };
        let step = s.number("horizontalstep", 1.).max(1.);
        let mut pts = vec![];
        let peak = if s.yes("autoscale") {
            v.history.iter().copied().fold(1., f64::max)
        } else {
            v.max
        };
        let factor = s.number(&format!("scale{suffix}"), 1.) as f64;
        for (i, y) in v.history.iter().rev().enumerate() {
            let offset = i as f32 * step;
            if offset >= r.w {
                break;
            }
            let x = if s.get("graphstart").eq_ignore_ascii_case("left") {
                r.x + offset
            } else {
                r.x + r.w - 1. - offset
            };
            let t = ((y * factor - v.min) / (peak - v.min).max(0.0001)).clamp(0., 1.) as f32;
            let h = (r.h - 1.).max(0.) * t;
            let end = if s.yes("flip") {
                r.y + h
            } else {
                r.y + r.h - 1. - h
            };
            if histogram {
                c.rect(
                    Area::new(
                        (x - step + 1.).max(r.x),
                        if s.yes("flip") { r.y } else { end },
                        step.min((x - r.x + 1.).max(1.)),
                        h,
                    ),
                    col,
                )
            } else {
                pts.push(pt(x, end))
            }
        }
        c.lines(&pts, col, s.number("linewidth", 1.));
    }
}

fn fraction(e: &Engine, s: &Section) -> f32 {
    let Some(v) = e.value(s.get("measurename")) else {
        return 0.;
    };
    let remainder = s.number("valueremainder", 0.) as f64;
    if remainder > 0. {
        (v.raw.rem_euclid(remainder) / remainder) as f32
    } else {
        v.ratio(v.raw) as f32
    }
}
fn angle(s: &Section, f: f32) -> (f32, f32) {
    (
        s.number("startangle", 0.),
        s.number("rotationangle", std::f32::consts::TAU) * f,
    )
}
fn draw_meter(c: &Canvas, e: &Engine, item: &Item, images: &Images, hover: bool) {
    let Item {
        s,
        kind,
        r,
        text,
        image,
    } = item;
    let r = *r;
    draw_background(c, r, s);
    let fraction = fraction(e, s);
    let state = c.state();
    match kind.as_str() {
        "string" => {
            let Some(t) = text else {
                c.restore(state);
                return;
            };
            let angle = s.number("angle", 0.);
            if angle != 0. {
                c.rotate(r.x, r.y, angle.to_degrees());
            }
            let effect = color(s.get("fonteffectcolor"), 0x80000000);
            match s.get("stringeffect").to_lowercase().as_str() {
                "shadow" => c.text(
                    t,
                    Area {
                        x: r.x + 1.,
                        y: r.y + 1.,
                        ..r
                    },
                    effect,
                ),
                "border" => {
                    for (dx, dy) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                        c.text(
                            t,
                            Area {
                                x: r.x + dx,
                                y: r.y + dy,
                                ..r
                            },
                            effect,
                        )
                    }
                }
                _ => {}
            }
            c.text(t, r, color(s.get("fontcolor"), 0xffffffff));
        }
        "shape" => {
            shapes(Some(c), s, r);
        }
        "bar" => {
            let flip = s.yes("flip");
            let bar = if s.get("barorientation").eq_ignore_ascii_case("horizontal") {
                let w = r.w * fraction;
                Area {
                    x: if flip { r.x + r.w - w } else { r.x },
                    w,
                    ..r
                }
            } else {
                let h = r.h * fraction;
                Area {
                    y: if flip { r.y } else { r.y + r.h - h },
                    h,
                    ..r
                }
            };
            c.rect(bar, color(s.get("barcolor"), 0xff00ff00))
        }
        "line" | "histogram" => graph(c, e, s, r, kind == "histogram"),
        "roundline" => {
            let (start, delta) = angle(s, fraction);
            let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
            let inner = s.number("linestart", 0.);
            let outer = s.number("linelength", r.w.min(r.h) / 2.);
            let col = color(s.get("linecolor"), 0xffffffff);
            if s.yes("solid") {
                let mid = (outer + inner) / 2.;
                c.arc(
                    Area::new(x - mid, y - mid, mid * 2., mid * 2.),
                    start.to_degrees(),
                    delta.to_degrees(),
                    col,
                    outer - inner,
                )
            } else {
                let (dy, dx) = (start + delta).sin_cos();
                c.lines(
                    &[
                        pt(x + inner * dx, y + inner * dy),
                        pt(x + outer * dx, y + outer * dy),
                    ],
                    col,
                    s.number("linewidth", 1.),
                );
            }
        }
        "image" | "rotator" | "button" | "bitmap" => {
            if let Some(Some(img)) = images.get(image) {
                let mut dest = r;
                let mut src = Area::new(0., 0., img.width, img.height);
                if kind == "rotator" {
                    let (a, b) = angle(s, fraction);
                    c.rotate(r.x + r.w / 2., r.y + r.h / 2., (a + b).to_degrees());
                    dest.x += r.w / 2. - s.number("offsetx", r.w / 2.);
                    dest.y += r.h / 2. - s.number("offsety", r.h / 2.);
                }
                if kind == "button" || kind == "bitmap" {
                    let count = if kind == "button" {
                        3.
                    } else {
                        s.number("bitmapframes", 1.).max(1.)
                    };
                    let frame = if kind == "button" {
                        if hover {
                            2.
                        } else {
                            0.
                        }
                    } else {
                        (fraction * count).floor().min(count - 1.)
                    };
                    if src.w > src.h {
                        src.w /= count;
                        src.x = frame * src.w
                    } else {
                        src.h /= count;
                        src.y = frame * src.h
                    }
                }
                if s.yes("preserveaspectratio") {
                    let k = (r.w / src.w).min(r.h / src.h);
                    dest.w = src.w * k;
                    dest.h = src.h * k;
                    dest.x += (r.w - dest.w) / 2.;
                    dest.y += (r.h - dest.h) / 2.;
                }
                let mut tint = color(s.get("imagetint"), 0xffffffff);
                if !s.get("imagealpha").is_empty() {
                    tint = (tint & 0xffffff)
                        | ((s.number("imagealpha", 255.).clamp(0., 255.) as u32) << 24)
                }
                c.image(img, dest, src, tint)
            }
        }
        _ => {}
    }
    c.restore(state)
}

type Images = HashMap<String, Option<Image>>;
struct Item {
    s: Section,
    kind: String,
    r: Area,
    text: Option<Text>,
    image: String,
}
mod bars;

pub struct Renderer {
    bars: Option<bars::Layer>,
    pub surface: Canvas,
    fonts: Fonts,
    images: Images,
    hits: Vec<(Area, Section)>,
    pub hover: String,
    pub factor: f32,
    pub missing: Vec<String>,
    pub tips: Vec<([i32; 4], Vec<u16>)>,
}
impl Renderer {
    pub fn new(cfg: &Config) -> Result<Self, String> {
        Ok(Self {
            bars: None,
            surface: Canvas::new(1, 1)?,
            fonts: Fonts::load(cfg),
            images: HashMap::new(),
            hits: vec![],
            hover: String::new(),
            factor: 1.,
            missing: vec![],
            tips: vec![],
        })
    }
    fn load(&mut self, cfg: &Config, name: &str) -> Option<(f32, f32)> {
        if name.is_empty() {
            return None;
        }
        if !self.images.contains_key(name) {
            if self.images.len() > 64 {
                self.images.clear()
            }
            let img = cfg.asset(name).and_then(|p| Image::load(&p));
            if img.is_none() && self.missing.len() < 20 {
                self.missing.push(format!("Không đọc được ảnh {name}"))
            }
            self.images.insert(name.into(), img);
        }
        self.images
            .get(name)?
            .as_ref()
            .map(|img| (img.width, img.height))
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<&Section> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, s)| s)
    }
    pub fn paint(&mut self, e: &Engine, scale: f32) -> Result<(), String> {
        let scale = if e.cfg.root.ends_with(crate::flat::DIR)
            && e.cfg
                .file
                .parent()
                .is_some_and(|p| p.ends_with("Music title"))
        {
            let option = e
                .cfg
                .vars
                .get("scalesonginformation")
                .map(|v| num(v, 0.8))
                .unwrap_or(0.8);
            scale * (option / 0.8).clamp(0.125, 2.5)
        } else {
            scale
        };
        if let Some(bars) = &self.bars {
            if self.factor == scale && bars.revision == e.revision {
                bars.draw(e, &mut self.surface);
                return Ok(());
            }
        }
        self.bars = None;
        self.factor = scale;
        self.surface.clear(1.);
        let global = e.cfg.global();
        let (mut width, mut height) = (1f32, 1f32);
        let mut prev = Area::default();
        let mut anchor = (0., 0.);
        let flat = e.cfg.root.ends_with(crate::flat::DIR);
        let mut items = Vec::new();
        for section in &e.cfg.sections {
            if section.get("meter").is_empty() {
                continue;
            }
            let mut s = e.resolve(section);
            if e.weather_active() && section.name.eq_ignore_ascii_case("MeterTemp") {
                s.set(
                    "tooltiptext",
                    format!("{} · Open-Meteo", crate::weather::label()),
                );
                s.set("postfix", "°");
                // The source uses a 255px centered box which covers the icon.
                s.set("w", "88");
                s.set("x", "48");
            }
            let kind = s.get("meter").to_lowercase();
            // Lowercase r uses the previous anchor, uppercase R the far edge.
            if crate::flat::is_settings(&e.cfg) {
                if s.name == "Background" {
                    s.set("solidcolor", "15,24,36,232")
                }
                if s.name == "MeterSubTitle" {
                    s.set("text","Prefer this app when it provides a Windows media session. Otherwise use the active player.");
                }
                if s.name.starts_with("MeterButtonBGSelected") {
                    let base = s.name.replace("Selected", "");
                    if let Some(crate::flat::Setting::Value(_, v)) =
                        crate::flat::setting(&e.cfg, &base)
                    {
                        s.set(
                            "hidden",
                            if e.cfg.vars.get("preferredplayer") == Some(&v) {
                                "0"
                            } else {
                                "1"
                            },
                        );
                    }
                }
                if s.get("leftmouseupaction").contains("ExecuteBatch") {
                    s.set("tooltiptext", "Nhập số và nhấn Enter để lưu, Esc để hủy");
                    s.set("w", "65");
                    s.set("h", "25");
                    s.set("x", "622");
                }
            }
            if flat && kind == "string" {
                if s.name.eq_ignore_ascii_case("Date")
                    && s.get("measurename").eq_ignore_ascii_case("msrdate")
                {
                    s.set("x", "300");
                    s.set("w", "600");
                    s.set("stringalign", "Center");
                    if !e.string(&s).is_ascii() {
                        s.set("fontface", "Segoe UI Light");
                        s.set("fontsize", "22")
                    }
                }
                if !s.name.to_lowercase().contains("shadow") && !s.name.starts_with("MeterGeneral")
                {
                    s.set("stringeffect", "Shadow");
                    s.set("fonteffectcolor", "0,20,40,90");
                }
            }
            let position = |raw: &str, a: f32, b: f32, size: f32| {
                if raw.ends_with('r') {
                    coord(raw, a, size)
                } else {
                    coord(raw, b, size)
                }
            };
            let mut r = Area::new(
                position(s.get("x"), anchor.0, prev.x, prev.w),
                position(s.get("y"), anchor.1, prev.y, prev.h),
                s.number("w", 0.),
                s.number("h", 0.),
            );
            anchor = (r.x, r.y);
            let mut text = None;
            let mut image = String::new();
            match kind.as_str() {
                "string" => {
                    let t = Text::new(&s, &e.string(&s), &self.fonts);
                    if r.w <= 0. || r.h <= 0. {
                        let (w, h) = t.measure(&self.surface, r.w);
                        if r.w <= 0. {
                            r.w = w
                        }
                        if r.h <= 0. {
                            r.h = h
                        }
                    }
                    let (ax, ay) = alignment(&s);
                    r.x -= r.w * ax as f32 / 2.;
                    r.y -= r.h * ay as f32 / 2.;
                    text = Some(t);
                }
                "shape" => {
                    let (w, h) = shapes(None, &s, r);
                    if r.w <= 0. {
                        r.w = w
                    }
                    if r.h <= 0. {
                        r.h = h
                    }
                }
                "image" | "rotator" | "button" | "bitmap" => {
                    let key = match kind.as_str() {
                        "button" => "buttonimage",
                        "bitmap" => "bitmapimage",
                        _ => "imagename",
                    };
                    image = e.format(&s, s.get(key));
                    if image.is_empty() && !s.get("measurename").is_empty() {
                        image = e.format(&s, "%1")
                    }
                    if !image.is_empty() {
                        let mut path = std::path::PathBuf::from(s.get("path"));
                        path.push(&image);
                        if path.extension().is_none() {
                            path.set_extension("png");
                        }
                        image = path.to_string_lossy().into_owned();
                    }
                    if let Some((mut w, mut h)) = self.load(&e.cfg, &image) {
                        let count = if kind == "button" {
                            3.
                        } else if kind == "bitmap" {
                            s.number("bitmapframes", 1.).max(1.)
                        } else {
                            1.
                        };
                        if w > h {
                            w /= count
                        } else {
                            h /= count
                        }
                        if r.w <= 0. {
                            r.w = if r.h > 0. { w * r.h / h } else { w }
                        }
                        if r.h <= 0. {
                            r.h = h * r.w / w
                        }
                    }
                }
                _ => {}
            }
            prev = r;
            if s.yes("hidden") {
                continue;
            }
            width = width.max(r.x + r.w);
            height = height.max(r.y + r.h);
            items.push(Item {
                s,
                kind,
                r,
                text,
                image,
            });
        }
        let bg = global.get("background");
        let mode = global.number("backgroundmode", 0.) as i32;
        if let Some((w, h)) = self.load(&e.cfg, bg) {
            if mode == 0 {
                width = width.max(w);
                height = height.max(h)
            }
            if mode == 3 {
                let [l, _, _, bottom] = list(global.get("backgroundmargins"));
                width = width.max(w + l);
                height += bottom;
            }
        }
        width = global.number("skinwidth", width).max(1.);
        height = global.number("skinheight", height).max(1.);
        let (w, h) = (
            (width * scale).ceil() as i32,
            (height * scale).ceil() as i32,
        );
        if w != self.surface.width || h != self.surface.height {
            self.surface = Canvas::new(w, h)?
        }
        self.bars = bars::Layer::compile(e, &items, &global, scale);
        let c = &self.surface;
        c.clear(scale);
        let full = Area::new(0., 0., width, height);
        draw_background(c, full, &global);
        if let Some(Some(image)) = self.images.get(bg) {
            if mode == 3 {
                background_image(c, full, image, &global)
            } else {
                let src = Area::new(0., 0., image.width, image.height);
                c.image(image, if mode == 0 { src } else { full }, src, 0xffffffff)
            }
        }
        self.hits.clear();
        self.tips.clear();
        self.hits.push((full, global));
        for item in items {
            let tip = item.s.get("tooltiptext");
            if !tip.is_empty() && !item.s.yes("tooltiphidden") {
                let r = item.r;
                let area = [r.x, r.y, r.x + r.w, r.y + r.h].map(|v| (v * scale).round() as i32);
                let text = e.format(&item.s, tip);
                self.tips.push((area, crate::wide(&text)))
            }
            if self.bars.is_none() {
                draw_meter(c, e, &item, &self.images, self.hover == item.s.name);
            }
            if item.kind == "button" || item.s.values.keys().any(|k| k.ends_with("action")) {
                self.hits.push((item.r, item.s))
            }
        }
        if let Some(bars) = &self.bars {
            bars.draw(e, &mut self.surface);
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn spectrum_fixture() -> (Engine, std::path::PathBuf) {
        let mut ini = String::from("[Rainmeter]\nUpdate=10\n[Variables]\nGain=0.45\n");
        for i in 0..101 {
            ini.push_str(&format!(
                "[Raw{i}]\nMeasure=Calc\nFormula=(1+Sin(Counter*0.12+{i}*0.29))*#Gain#\n"
            ));
        }
        for i in 0..101 {
            ini.push_str(&format!(
                "[Avg{i}]\nMeasure=Calc\nFormula=(Raw{}+Raw{i}+Raw{})/3+0.005\nAverageSize=5\n",
                i.max(1) - 1,
                (i + 1).min(100)
            ));
        }
        for i in 0..75 {
            ini.push_str(&format!("[Bar{i}]\nMeter=Bar\nMeasureName=Avg{i}\nBarColor=120,191,255,190\nX=6R\nW=6\nH=150\nBarOrientation=Vertical\n"));
        }
        let path = std::env::current_dir().unwrap().join(format!(
            "target/bars-{}-{:?}.ini",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, ini).unwrap();
        (Engine::open(&path, Default::default()).unwrap(), path)
    }

    #[test]
    #[ignore = "Run with cargo test --release profile_frames -- --ignored --nocapture"]
    fn profile_frames() {
        use std::time::{Duration, Instant};
        let _gdi = crate::graphics::GdiPlus::start().unwrap();
        let (mut engine, path) = spectrum_fixture();
        let mut renderer = Renderer::new(&engine.cfg).unwrap();
        let (mut update, mut paint) = (Duration::ZERO, Duration::ZERO);
        for i in 0..1050 {
            let start = Instant::now();
            assert!(engine.update());
            let split = Instant::now();
            renderer.paint(&engine, 1.).unwrap();
            if i >= 50 {
                update += split - start;
                paint += split.elapsed();
            }
        }
        assert_eq!(renderer.surface.width, 900);
        eprintln!("75 bars, 1000 frames: update {update:?}, paint {paint:?}");
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn cached_bars_respect_alpha_zoom_actions_and_overlap() {
        let _gdi = crate::graphics::GdiPlus::start().unwrap();
        let (mut e, path) = spectrum_fixture();
        let mut r = Renderer::new(&e.cfg).unwrap();
        r.paint(&e, 1.).unwrap();
        assert!(r.bars.is_some());
        let initial = r.surface.pixels().to_vec();
        assert_eq!(initial[149 * 900 + 7], 0xbe598ebe); // 120,191,255 at alpha 190
        assert_eq!(initial[149 * 900 + 5], 0);
        assert!(e.update());
        r.paint(&e, 1.).unwrap();
        assert_ne!(r.surface.pixels(), initial);
        e.action(
            "[!SetVariable Gain 0][!SetOption Bar0 BarColor 255,0,0,128][!SetOption Bar0 Flip 1]",
        );
        e.update();
        assert_eq!(e.value("raw0").unwrap().raw, 0.);
        r.paint(&e, 1.25).unwrap();
        assert!(r.bars.is_some());
        assert_eq!(r.surface.width, 1125);
        assert_eq!(r.surface.pixels()[8], 0x80800000);
        assert_eq!(r.surface.pixels()[7], 0x40400000);
        e.action("[!SetOption Bar1 X 6]");
        r.paint(&e, 1.).unwrap();
        assert!(r.bars.is_none());
        let ini = std::fs::read_to_string(&path)
            .unwrap()
            .replacen("H=150", "H=[Avg0]", 1);
        std::fs::write(&path, ini).unwrap();
        let dynamic = Engine::open(&path, Default::default()).unwrap();
        let mut r = Renderer::new(&dynamic.cfg).unwrap();
        r.paint(&dynamic, 1.).unwrap();
        assert!(r.bars.is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn unchanged_formatted_clock_skips_redraw() {
        let path = std::env::current_dir()
            .unwrap()
            .join(format!("target/clock-{}.ini", std::process::id()));
        std::fs::write(&path,"[Clock]\nMeasure=Time\nTimeStamp=1000\nFormat=%M\n[Label]\nMeter=String\nMeasureName=Clock\n").unwrap();
        let mut e = Engine::open(&path, Default::default()).unwrap();
        assert!(!e.update());
        e.action("!SetOption Clock TimeStamp 1180");
        assert!(e.update());
        assert!(!e.update());
        let ini = std::fs::read_to_string(&path).unwrap() + "Text=[Clock:Timestamp]\n";
        std::fs::write(&path, ini).unwrap();
        let mut e = Engine::open(&path, Default::default()).unwrap();
        assert!(e.update());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn formats() {
        assert_eq!(color("12,34,56,128", 0), 0x800c2238);
        assert_eq!(color("0C223880", 0), 0x800c2238);
        assert_eq!(coord("(4*2)R", 10., 100.), 118.);
        assert_eq!(coord("-3r", 10., 100.), 7.);
    }
}
