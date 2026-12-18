use crate::{
    audio, expr,
    ini::{expand, Config, Section, Vars},
    media,
    stats::{self, Stats},
    weather,
};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
};

#[derive(Default)]
pub struct Value {
    pub raw: f64,
    pub min: f64,
    pub max: f64,
    pub text: Option<String>,
    pub history: VecDeque<f64>,
    condition: Option<bool>,
    matches: u32,
    thresholds: [bool; 3],
    average: VecDeque<f64>,
}
impl Value {
    fn smooth(&mut self, raw: f64, avg: usize) -> f64 {
        if avg <= 1 {
            return raw;
        }
        self.average.push_back(raw);
        while self.average.len() > avg {
            self.average.pop_front();
        }
        self.average.iter().sum::<f64>() / self.average.len() as f64
    }
    fn remember(&mut self) {
        if self.history.len() >= 1024 {
            self.history.pop_front();
        }
        self.history.push_back(self.raw);
    }

    pub fn ratio(&self, v: f64) -> f64 {
        if self.max <= self.min {
            0.
        } else {
            ((v - self.min) / (self.max - self.min)).clamp(0., 1.)
        }
    }
    pub fn display(&self, s: &Section) -> String {
        if let Some(t) = &self.text {
            return t.clone();
        }
        let mut n = if s.yes("percentual") {
            self.ratio(self.raw) * 100.
        } else {
            self.raw
        };
        let scale = expr::eval(s.get("scale"), |_| None).unwrap_or(1.);
        if scale != 0. {
            n /= scale
        }
        let auto = s.number("autoscale", 0.) as u32;
        let base = if auto == 2 || auto == 4 { 1000. } else { 1024. };
        let mut i = 0;
        if auto > 0 {
            while i < 5 && (n.abs() >= base || (i == 0 && auto >= 3)) {
                n /= base;
                i += 1;
            }
        }
        let places = s.number("numofdecimals", 0.).clamp(0., 10.) as usize;
        format!("{n:.places$}{}", ["", " k", " M", " G", " T", " P"][i])
    }
}

// Resolve the common numeric measures once. Options with live [section]
// references or side effects continue to use the full evaluator below.
enum Source {
    Formula(expr::Program),
    Band(usize),
}
struct Numeric {
    id: String,
    source: Source,
    average: usize,
    divider: i32,
}
impl Numeric {
    fn compile(s: &Section, k: &str) -> Option<Self> {
        if s.values.iter().any(|(key, v)| {
            v.contains('[')
                || !matches!(
                    key.as_str(),
                    "measure"
                        | "plugin"
                        | "formula"
                        | "averagesize"
                        | "updatedivider"
                        | "parent"
                        | "type"
                        | "bandidx"
                        | "channel"
                        | "group"
                        | "dynamicvariables"
                )
        }) {
            return None;
        }
        let source = match k {
            "calc" => Source::Formula(expr::Program::compile(s.get("formula"))?),
            "audiolevel" if s.get("type").eq_ignore_ascii_case("band") => {
                Source::Band(s.number("bandidx", 0.) as usize)
            }
            _ => return None,
        };
        Some(Self {
            id: s.name.to_lowercase(),
            source,
            average: s.number("averagesize", 1.).clamp(1., 1024.) as usize,
            divider: s.number("updatedivider", 1.) as i32,
        })
    }
}
#[derive(Default)]
struct Plan {
    measures: Vec<(usize, Option<Numeric>)>,
    sample_stats: bool,
    history: bool,
    clock_text: bool,
}
impl Plan {
    fn build(cfg: &Config) -> Self {
        let mut plan = Self {
            clock_text: true,
            ..Self::default()
        };
        for (index, section) in cfg.sections.iter().enumerate() {
            if section.get("measure").is_empty() && section.get("meter").is_empty() {
                continue;
            }
            let s = section.resolved(&cfg.vars);
            let meter = s.get("meter").to_ascii_lowercase();
            // Time values change every second even when only %H or %M is visible.
            // Skip presentation only for skins that depend on the formatted text.
            if !meter.is_empty() {
                plan.clock_text &= matches!(meter.as_str(), "string" | "image")
                    && !s.values.values().any(|v| v.contains('['));
            }
            plan.history |= matches!(meter.as_str(), "line" | "histogram") || meter.contains('[');
            if !section.get("measure").is_empty() {
                let k = kind(&s);
                plan.clock_text &= k == "time";
                plan.sample_stats |= matches!(
                    k.as_str(),
                    "cpu"
                        | "uptime"
                        | "time"
                        | "physicalmemory"
                        | "virtualmemory"
                        | "swapmemory"
                        | "memory"
                        | "power"
                        | "process"
                        | "netin"
                        | "netout"
                        | "nettotal"
                ) || k.contains('[');
                plan.measures.push((index, Numeric::compile(&s, &k)));
            }
        }
        plan
    }
}

pub struct Engine {
    pub revision: u64,
    plan: Option<Plan>,
    pub cfg: Config,
    stats: Stats,
    pub data: HashMap<String, Value>,
    pub tick: u64,
    network: bool,
    player: Option<media::Player>,
    weather: Option<weather::Weather>,
    spectrum: Option<audio::Analyzer>,
    quiet_frames: u32,
    settle_frames: Option<u32>,
    wifi: Option<media::Wifi>,
    volume: Option<f64>,
    pub device_error: Option<String>,

    pub interval: Option<u32>,
}
pub const METERS: &[&str] = &[
    "string",
    "bar",
    "line",
    "histogram",
    "roundline",
    "shape",
    "image",
    "rotator",
    "button",
    "bitmap",
];
const MEASURES: &[&str] = &[
    "time",
    "uptime",
    "cpu",
    "physicalmemory",
    "swapmemory",
    "memory",
    "process",
    "virtualmemory",
    "freediskspace",
    "netin",
    "netout",
    "nettotal",
    "calc",
    "string",
    "power",
    "sysinfo",
    "audiolevel",
    "win7audioplugin",
    "wifistatus",
    "nowplaying",
];
fn kind(s: &Section) -> String {
    let ty = s.get("measure").to_lowercase();
    if ty == "plugin" {
        let plugin = s
            .get("plugin")
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_lowercase()
            .trim_end_matches(".dll")
            .to_string();
        if plugin == "powerplugin" {
            "power".into()
        } else {
            plugin
        }
    } else {
        ty
    }
}
// Literal alternatives, anchors and whitespace as used by Flat Blue genres.
// No backtracking on untrusted patterns.
fn matches_text(input: &str, pattern: &str) -> bool {
    let insensitive = pattern.starts_with("(?i)");
    let pattern = pattern.strip_prefix("(?i)").unwrap_or(pattern);
    let input = if insensitive {
        input.to_lowercase()
    } else {
        input.to_owned()
    };
    pattern.split('|').take(64).any(|p| {
        let left = p.starts_with('^');
        let right = p.ends_with('$');
        let value = p
            .trim_start_matches('^')
            .trim_end_matches('$')
            .replace(r"\s", " ");
        let v = if insensitive {
            value.to_lowercase()
        } else {
            value
        };
        match (left, right) {
            (true, true) => input == v,
            (true, false) => input.starts_with(&v),
            (false, true) => input.ends_with(&v),
            _ => input.contains(&v),
        }
    })
}
fn substitute(mut text: String, rules: &str) -> String {
    for r in rules.split("\",\"").take(64) {
        let Some((old, new)) = r.split_once("\":\"") else {
            continue;
        };
        let old = old.trim_start_matches('"');
        let new = new.trim_end_matches('"');
        if old.is_empty() {
            if text.is_empty() {
                text = new.into()
            }
        } else if text.len() + text.matches(old).count() * new.len() < 32768 {
            text = text.replace(old, new)
        }
    }
    text
}

impl Engine {
    pub fn open(path: &Path, vars: Vars) -> Result<Self, String> {
        let mut cfg = Config::load(path, vars)?;
        let mut network = false;
        let (mut player, mut spectrum, mut wifi, mut volume) = (None, None, None, None);
        let weather = cfg
            .section("mweatherrss")
            .filter(|sec| {
                kind(sec) == "webparser"
                    && sec
                        .get("url")
                        .to_ascii_lowercase()
                        .starts_with("http://wxdata.weather.com/wxdata/weather/local/")
            })
            .map(|_| {
                weather::Weather::new(
                    cfg.file.ends_with("Weather F.ini")
                        || cfg
                            .vars
                            .get("postfix")
                            .is_some_and(|u| u.eq_ignore_ascii_case("F")),
                )
            });
        let is_factory = cfg
            .section("scriptfactorybars")
            .is_some_and(|s| s.get("sectionname") == "MeterBar%%");
        if is_factory {
            cfg.generate_bars()?
        }

        let mut meters = 0;
        let mut stats = Stats::default();
        for sec in &cfg.sections {
            let s = sec.resolved(&cfg.vars);
            let m = s.get("meter").to_lowercase();
            let k = kind(&s);
            if !m.is_empty() {
                if METERS.contains(&m.as_str()) {
                    meters += 1
                } else {
                    cfg.warnings.push(format!("[{}] Meter={m}", s.name))
                }
            }
            if k == "process" {
                stats.watch_processes()
            }
            let processor = s.number("processor", 0.) as u32;
            if k == "cpu" && processor > 0 && !stats.use_cpu(processor) {
                cfg.warnings
                    .push(format!("[{}] Không đọc được CPU {processor}", s.name))
            }
            if k.starts_with("net") {
                network = true
            }
            match k.as_str() {
                "inputtext" if crate::flat::is_settings(&cfg) => continue,
                "webparser" if weather.is_some() => continue,
                "script"
                    if is_factory
                        && matches!(
                            s.name.to_ascii_lowercase().as_str(),
                            "scriptfactorybars" | "scriptrefresher"
                        ) =>
                {
                    continue
                }
                "audiolevel"
                    if s.get("parent").is_empty()
                        && !s.get("port").eq_ignore_ascii_case("input") =>
                {
                    spectrum = Some(audio::Analyzer::new(&s))
                }
                "nowplaying"
                    if player.is_none()
                        && (!is_factory
                            || cfg
                                .vars
                                .get("enabledynamiccolors")
                                .is_some_and(|v| v == "1")) =>
                {
                    player = Some(media::Player::new(
                        cfg.vars.get("preferredplayer").cloned().unwrap_or_default(),
                    ))
                }
                "wifistatus" => wifi = Some(media::Wifi::default()),
                "win7audioplugin" => volume = Some(0.),
                _ => {}
            }
            if !k.is_empty() && !MEASURES.contains(&k.as_str()) {
                cfg.warnings.push(format!("[{}] Measure={k}", s.name))
            }
            if s.values.iter().any(|(k, v)| {
                k.ends_with("action") && v.contains("[\"") && !crate::flat::recognized(v)
            }) {
                cfg.warnings
                    .push(format!("[{}] Không thực thi lệnh ngoài", s.name))
            }
        }
        if meters == 0 {
            return Err(format!(
                "Không có Meter được hỗ trợ trong {}\n{}",
                path.display(),
                cfg.warnings.join("\n")
            ));
        }
        let ms = if crate::flat::is_settings(&cfg) {
            -1.
        } else {
            cfg.global().number("update", 1000.)
        };
        let interval =
            (ms >= 0.).then_some(ms.clamp(crate::frame::FAST_MS as f32, 1_000_000.) as u32);
        // Only the static Flat Blue visualizer has no other changing content.
        // Wait for its rolling averages to drain before skipping identical frames.
        let settle_frames = (is_factory
            && cfg.root.ends_with(crate::flat::DIR)
            && cfg.file.ends_with("Visualizer/Visualizer.ini")
            && cfg
                .vars
                .get("enabledynamiccolors")
                .is_some_and(|v| v == "0"))
        .then(|| {
            cfg.vars
                .get("averagesize")
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(5)
                .clamp(1, 1024)
        });
        let mut e = Self {
            revision: 0,
            plan: None,
            cfg,
            quiet_frames: 0,
            settle_frames,
            stats,
            data: HashMap::new(),
            tick: 0,
            network,
            player,
            weather,
            spectrum,
            wifi,
            volume,
            device_error: None,
            interval,
        };
        e.update();
        let act = e.cfg.global().get("onrefreshaction").to_string();
        e.action(&act);
        Ok(e)
    }
    pub fn value(&self, name: &str) -> Option<&Value> {
        self.data.get(&name.to_lowercase())
    }
    fn calc(&self, s: &str) -> Option<f64> {
        expr::eval(s, |name| self.lookup(name))
    }
    fn lookup(&self, name: &str) -> Option<f64> {
        match name {
            "counter" => Some(self.tick as f64),
            _ => self.data.get(name).map(|v| v.raw),
        }
    }
    pub fn refs(&self, source: &str) -> String {
        if !source.contains('[') {
            return source.into();
        }
        let mut out = String::new();
        let mut rest = source;
        while let Some((a, b)) = rest.split_once('[') {
            out.push_str(a);
            if let Some((key, tail)) = b.split_once(']') {
                let (name, modifier) = key.split_once(':').unwrap_or((key, ""));
                if let Some(val) = self.value(name.trim_start_matches('&')) {
                    let v = match modifier.to_lowercase().as_str() {
                        "timestamp" => val.raw.to_string(),
                        "maxvalue" => val.max.to_string(),
                        "minvalue" => val.min.to_string(),
                        "percent" => format!("{:.0}", val.ratio(val.raw) * 100.),
                        k => {
                            if let Ok(n) = k.parse::<usize>() {
                                format!("{:.*}", n.min(10), val.raw)
                            } else {
                                val.text.clone().unwrap_or_else(|| val.raw.to_string())
                            }
                        }
                    };
                    if out.len() + v.len() > 32768 {
                        break;
                    }
                    out.push_str(&v);
                    rest = tail;
                    continue;
                }
            }
            out.push('[');
            rest = b;
        }
        out.push_str(rest);
        out
    }
    pub fn resolve(&self, section: &Section) -> Section {
        let mut s = section.resolved(&self.cfg.vars);
        for (k, v) in &mut s.values {
            if !k.ends_with("action") && v.contains('[') {
                *v = self.refs(v)
            }
        }
        s
    }
    pub fn issues(&self) -> impl Iterator<Item = &String> {
        self.cfg
            .warnings
            .iter()
            .chain(&self.device_error)
            .chain(self.weather.as_ref().and_then(|w| w.error.as_ref()))
            .chain(self.spectrum.as_ref().and_then(|a| a.error.as_ref()))
    }
    pub fn weather_active(&self) -> bool {
        self.weather.is_some()
    }
    pub fn pointer_action(&mut self, action: &str) -> Result<bool, String> {
        // Only explicit pointer events reach the audio controls.
        let action = expand(action, &self.cfg.vars);
        let mut changed = false;
        for cmd in commands(&action).into_iter().take(16) {
            let args = words(cmd.trim().trim_start_matches('!'));
            if args.len() < 3 || !args[0].eq_ignore_ascii_case("commandmeasure") {
                continue;
            }
            let Some(sec) = self.cfg.section(&args[1].to_lowercase()) else {
                continue;
            };
            match kind(sec).as_str() {
                "win7audioplugin" => {
                    audio::change_volume(&args[2]).map_err(|e| e.to_string())?;
                    changed = true;
                }
                "nowplaying" => {
                    if let Some(p) = &self.player {
                        p.command(&args[2]);
                    }
                }
                _ => {}
            }
        }
        let refresh = self.action(&action);
        if changed {
            self.update();
        }
        Ok(refresh)
    }
    pub fn string(&self, s: &Section) -> String {
        let t: String = if s.get("text").is_empty() && !s.get("measurename").is_empty() {
            "%1".to_string()
        } else {
            s.get("text").into()
        };
        let t = self.format(s, &t);
        let t = format!("{}{}{}", s.get("prefix"), t, s.get("postfix"));
        Self::string_case(s, t)
    }
    pub fn format(&self, s: &Section, source: &str) -> String {
        if !source.contains('%') {
            return source.to_string();
        }
        let mut t = source.to_string();
        let count = if s.values.contains_key("measurename2") {
            32
        } else {
            1
        };
        for n in (1..=count).rev() {
            let key = if n == 1 {
                "measurename".into()
            } else {
                format!("measurename{n}")
            };
            let name = s.get(&key);
            if name.is_empty() {
                continue;
            }
            let replace = self.value(name).map(|v| v.display(s)).unwrap_or_default();
            let k = format!("%{n}");
            if replace == "N/A" {
                t = t.replace(&format!("{k}%"), "N/A");
            }
            if t.len() + t.matches(&k).count() * replace.len() <= 32768 {
                t = t.replace(&k, &replace)
            }
        }
        t
    }
    fn string_case(s: &Section, t: String) -> String {
        match s.get("stringcase").to_lowercase().as_str() {
            "upper" => t.to_uppercase(),
            "lower" => t.to_lowercase(),
            "proper" => t
                .split_inclusive(' ')
                .map(|w| {
                    let mut it = w.chars();
                    it.next().map_or(String::new(), |c| {
                        format!("{}{}", c.to_uppercase(), it.as_str().to_lowercase())
                    })
                })
                .collect(),
            _ => t,
        }
    }

    fn read(&self, k: &str, s: &Section) -> (f64, f64, Option<String>) {
        let sys = &self.stats;
        match k {
            "audiolevel" => (
                self.spectrum.as_ref().map_or(0., |a| a.spectrum.read(s)),
                1.,
                None,
            ),
            "win7audioplugin" => (self.volume.unwrap_or(-1.), 100., None),
            "wifistatus" => self.wifi.as_ref().map_or((0., 100., None), |w| w.value(s)),
            "webparser" => self
                .weather
                .as_ref()
                .map_or((0., 1., Some(String::new())), |w| w.value(s)),
            "nowplaying" => self
                .player
                .as_ref()
                .map_or((0., 1., Some(String::new())), |p| p.value(s)),
            "script" | "colorextract" | "spotifyplugin" => (0., 1., Some(String::new())),
            "cpu" => (sys.cpu_usage(s.number("processor", 0.) as u32), 100., None),
            "process" => (sys.process(s.get("processname")), 1., None),
            "time" => stats::clock(&sys.clock, s),
            "uptime" => {
                let n = s.get("secondsvalue").parse().unwrap_or(sys.uptime);
                (n as f64, 86400., Some(stats::uptime(n, s.get("format"))))
            }
            "string" => (
                s.get("string").parse().unwrap_or(0.),
                1.,
                Some(s.get("string").into()),
            ),
            "calc" => (self.calc(s.get("formula")).unwrap_or(0.), 1., None),
            "physicalmemory" | "virtualmemory" | "swapmemory" | "memory" => {
                let m = &sys.memory;
                let (total, free) = match k {
                    "physicalmemory" => (m.ullTotalPhys, m.ullAvailPhys),
                    "memory" => (
                        m.ullTotalPageFile.saturating_add(m.ullTotalPhys),
                        m.ullAvailPageFile.saturating_add(m.ullAvailPhys),
                    ),
                    _ => (m.ullTotalPageFile, m.ullAvailPageFile),
                };
                (
                    if s.yes("total") {
                        total
                    } else {
                        total.saturating_sub(free)
                    } as f64,
                    total as f64,
                    None,
                )
            }
            "freediskspace" => stats::disk(s),
            "netin" | "netout" | "nettotal" => {
                let n = match k {
                    "netin" => sys.net.0,
                    "netout" => sys.net.1,
                    _ => sys.net.0 + sys.net.1,
                };
                let bits = if s.yes("usebits") { 8. } else { 1. };
                let speed = s.get(&format!("{k}speed")).parse::<f64>().unwrap_or(0.);
                (n * bits, speed * bits / 8., None)
            }
            "power" => {
                let p = &sys.power;
                match s.get("powerstate").to_lowercase().as_str() {
                    "acline" => (p.ACLineStatus as f64, 1., None),
                    "lifetime" => (p.BatteryLifeTime as f64, 86400., None),
                    "status" => (p.BatteryFlag as f64, 255., None),
                    _ if p.BatteryLifePercent > 100 => (0., 100., Some("N/A".into())),
                    _ => (p.BatteryLifePercent as f64, 100., None),
                }
            }
            "sysinfo" => {
                let key = s.get("sysinfotype").to_lowercase();
                let t = match key.as_str() {
                    "computer_name" | "computername" => self.cfg.vars.get("computername").cloned(),
                    "user_name" | "username" => self.cfg.vars.get("username").cloned(),
                    "os_bits" => Some(usize::BITS.to_string()),
                    "num_cpus" => std::thread::available_parallelism()
                        .ok()
                        .map(|n| n.to_string()),
                    _ => None,
                };
                (
                    t.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0.),
                    1.,
                    t,
                )
            }
            _ => (0., 1., Some("N/A".into())),
        }
    }
    pub fn suspend(&mut self) {
        if let Some(a) = &mut self.spectrum {
            a.pause()
        }
    }
    /// False means the previously drawn surface is still current.
    pub fn update(&mut self) -> bool {
        if let Some(audio) = &mut self.spectrum {
            audio.update();
            if let Some(frames) = self.settle_frames {
                if audio.spectrum.quiet() {
                    if self.quiet_frames >= frames {
                        self.tick += 1;
                        return false;
                    }
                    self.quiet_frames += 1;
                } else {
                    self.quiet_frames = 0;
                }
            }
        }
        if let Some(player) = &mut self.player {
            player.poll()
        }
        if let Some(weather) = &mut self.weather {
            weather.poll()
        }
        if let Some(wifi) = &mut self.wifi {
            *wifi = media::Wifi::current()
        }
        if self.volume.is_some() {
            match audio::volume() {
                Ok(v) => {
                    self.volume = Some(v);
                    self.device_error = None;
                }
                Err(e) => {
                    self.volume = Some(-1.);
                    self.device_error = Some(e.to_string())
                }
            }
        }
        let mut redraw = self.plan.is_none();
        if redraw {
            self.plan = Some(Plan::build(&self.cfg));
        }
        let plan = self.plan.as_ref().unwrap();
        redraw |= !plan.clock_text;
        if plan.sample_stats && (self.spectrum.is_none() || self.tick.is_multiple_of(60)) {
            self.stats.sample(self.network);
        }
        let mut actions = Vec::new();
        for (index, compiled) in &plan.measures {
            if let Some(m) = compiled {
                if self.tick > 0
                    && (m.divider < 0 || !self.tick.is_multiple_of(m.divider.max(1) as u64))
                {
                    continue;
                }
                let raw = match &m.source {
                    Source::Formula(p) => p.run(|name| self.lookup(name)).unwrap_or(0.),
                    Source::Band(i) => self
                        .spectrum
                        .as_ref()
                        .map_or(0., |a| a.spectrum.band(*i) as f64),
                };
                let val = if let Some(v) = self.data.get_mut(&m.id) {
                    v
                } else {
                    self.data.entry(m.id.clone()).or_default()
                };
                val.raw = val.smooth(raw, m.average);
                val.min = 0.;
                val.max = 1.;
                val.text = None;
                if plan.history {
                    val.remember();
                }
                continue;
            }
            let section = &self.cfg.sections[*index];
            let s = self.resolve(section);
            let id = s.name.to_lowercase();
            let divider = s.number("updatedivider", 1.) as i32;
            if self.tick > 0 && (divider < 0 || !self.tick.is_multiple_of(divider.max(1) as u64)) {
                continue;
            }
            if s.yes("paused") {
                continue;
            }
            let k = kind(&s);
            let (mut raw, default_max, mut text) = self.read(&k, &s);
            let units = if k.starts_with("net") && !s.yes("usebits") {
                8.
            } else {
                1.
            };
            let min = self
                .calc(s.get("minvalue"))
                .map(|v| v / units)
                .unwrap_or(if k == "process" { -1. } else { 0. });
            let mut max = self
                .calc(s.get("maxvalue"))
                .map(|v| v / units)
                .unwrap_or(default_max);
            if max <= min {
                max = self.value(&id).map_or(1., |v| v.max).max(raw).max(min + 1.)
            }
            if s.yes("invertmeasure") {
                raw = max + min - raw
            }
            if s.yes("disabled") {
                raw = 0.;
                text = None
            }
            // IfCondition may refer to the measure being evaluated.
            self.data.entry(id.clone()).or_default().raw = raw;
            let condition = if !s.get("ifcondition").is_empty() {
                self.calc(s.get("ifcondition"))
                    .map(|v| (v != 0., "iftrueaction", "iffalseaction"))
            } else {
                None
            };
            let val = self.data.get_mut(&id).unwrap();
            let avg = s.number("averagesize", 1.).clamp(1., 1024.) as usize;
            raw = val.smooth(raw, avg);
            if !s.get("substitute").is_empty() {
                text = Some(substitute(
                    text.unwrap_or_else(|| raw.to_string()),
                    s.get("substitute"),
                ))
            }
            for (i, (key, action)) in [
                ("ifabovevalue", "ifaboveaction"),
                ("ifbelowvalue", "ifbelowaction"),
                ("ifequalvalue", "ifequalaction"),
            ]
            .into_iter()
            .enumerate()
            {
                let Some(n) = expr::eval(s.get(key), |_| None) else {
                    continue;
                };
                let hit = match i {
                    0 => raw > n,
                    1 => raw < n,
                    _ => raw == n,
                };
                if hit && !val.thresholds[i] {
                    actions.push(s.get(action).to_string())
                }
                val.thresholds[i] = hit;
            }
            if !s.get("ifmatch").is_empty() {
                let input = text.clone().unwrap_or_else(|| raw.to_string());
                for index in 0..32 {
                    let suffix = if index == 0 {
                        String::new()
                    } else {
                        (index + 1).to_string()
                    };
                    let pattern = s.get(&format!("ifmatch{suffix}"));
                    if pattern.is_empty() {
                        break;
                    }
                    let yes = matches_text(&input, pattern);
                    let mask = 1 << index;
                    if self.tick == 0 || yes != (val.matches & mask != 0) || s.yes("ifmatchmode") {
                        let event = if yes {
                            "ifmatchaction"
                        } else {
                            "ifnotmatchaction"
                        };
                        let command = s.get(&format!("{event}{suffix}"));
                        if !command.is_empty() {
                            actions.push(command.to_string())
                        }
                    }
                    val.matches = (val.matches & !mask) | if yes { mask } else { 0 };
                }
            }
            val.raw = raw;
            val.min = min;
            val.max = max;
            redraw |= text.is_none() || val.text != text;
            val.text = text;
            if plan.history {
                val.remember();
            }
            if let Some((yes, on, off)) = condition {
                if val.condition.replace(yes) != Some(yes) || s.yes("ifconditionmode") {
                    actions.push(s.get(if yes { on } else { off }).to_string())
                }
            }
        }
        self.tick += 1;
        for action in actions {
            self.action(&action);
        }
        redraw || self.plan.is_none()
    }

    /// Only local state changes are allowed. No shell, file writing or plugin dispatch.
    pub fn action(&mut self, raw: &str) -> bool {
        let action = self.refs(&expand(raw, &self.cfg.vars));
        let mut refresh = false;
        for part in commands(&action).into_iter().take(64) {
            let args = words(part.trim().trim_start_matches('!'));
            let get = |n: usize| args.get(n).map(String::as_str).unwrap_or("");
            let cmd = get(0)
                .to_lowercase()
                .trim_start_matches("rainmeter")
                .to_string();
            let target = get(1).to_lowercase();
            if cmd == "refresh" {
                refresh = true;
                continue;
            }
            if matches!(
                cmd.trim_end_matches("group"),
                "setvariable"
                    | "setoption"
                    | "movemeter"
                    | "showmeter"
                    | "hidemeter"
                    | "togglemeter"
                    | "enablemeasure"
                    | "disablemeasure"
                    | "togglemeasure"
                    | "pausemeasure"
                    | "unpausemeasure"
            ) {
                self.revision = self.revision.wrapping_add(1);
                self.plan = None;
            }
            if cmd == "setvariable" && !target.is_empty() {
                self.cfg.vars.insert(target, get(2).into());
                continue;
            }
            if target.is_empty() {
                continue;
            }
            let style = if cmd.starts_with("setoption") && get(2).eq_ignore_ascii_case("meterstyle")
            {
                self.cfg
                    .section(&get(3).to_lowercase())
                    .map(|s| s.values.clone())
            } else {
                None
            };
            let group = cmd.ends_with("group");
            for sec in &mut self.cfg.sections {
                let matches = if group {
                    sec.get("group")
                        .split('|')
                        .any(|g| g.eq_ignore_ascii_case(&target))
                } else {
                    sec.name.eq_ignore_ascii_case(&target) || target == "*"
                };
                if !matches {
                    continue;
                }
                match cmd.trim_end_matches("group") {
                    "setoption" if !get(2).is_empty() => {
                        if let Some(style) = &style {
                            sec.values.extend(style.clone())
                        }
                        sec.set(get(2), get(3))
                    }
                    "hidemeter" => sec.set("hidden", "1"),
                    "showmeter" => sec.set("hidden", "0"),
                    "togglemeter" => sec.set("hidden", if sec.yes("hidden") { "0" } else { "1" }),
                    "enablemeasure" => sec.set("disabled", "0"),
                    "disablemeasure" => sec.set("disabled", "1"),
                    "togglemeasure" => {
                        sec.set("disabled", if sec.yes("disabled") { "0" } else { "1" })
                    }
                    "pausemeasure" => sec.set("paused", "1"),
                    "unpausemeasure" => sec.set("paused", "0"),
                    _ => {}
                }
            }
            if cmd == "movemeter" {
                if let Some(sec) = self
                    .cfg
                    .sections
                    .iter_mut()
                    .find(|s| s.name.eq_ignore_ascii_case(get(3)))
                {
                    sec.set("x", get(1));
                    sec.set("y", get(2))
                }
            }
        }
        refresh
    }
}

fn commands(mut s: &str) -> Vec<&str> {
    s = s.trim();
    if s.get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("!execute"))
    {
        s = s[8..].trim_start()
    }
    if s.starts_with('!') {
        return vec![s];
    }
    let mut result = vec![];
    let mut start = 0;
    let mut level = 0;
    let mut quoted = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '[' if !quoted => {
                if level == 0 {
                    start = i + 1
                }
                level += 1
            }
            ']' if !quoted && level > 0 => {
                level -= 1;
                if level == 0 && s[start..i].trim().starts_with('!') {
                    result.push(&s[start..i])
                }
            }
            _ => {}
        }
    }
    result
}
fn words(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut word = String::new();
    let mut quoted = false;
    for c in s.chars() {
        if c == '"' {
            quoted = !quoted
        } else if c.is_whitespace() && !quoted {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word))
            }
        } else {
            word.push(c)
        }
    }
    if !word.is_empty() {
        out.push(word)
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actions() {
        assert_eq!(
            commands(r#"["ignore"][!SetOption Label Text "test space"][!Redraw]"#),
            [r#"!SetOption Label Text "test space""#, "!Redraw"]
        );
        assert_eq!(
            words(r#"SetOption Label Text "test space""#)[3],
            "test space"
        );
    }
    #[test]
    fn genre_rules() {
        assert!(matches_text("Progressive House", r"EDM|Progressive\sHouse"));
        assert!(!matches_text("House music", "^House$"));
        assert!(matches_text("POP", "(?i)^pop$"));
    }
    #[test]
    fn formatting() {
        let mut s = Section::default();
        s.set("autoscale", "1");
        s.set("numofdecimals", "1");
        let v = Value {
            raw: 1536.,
            max: 2048.,
            ..Default::default()
        };
        assert_eq!(v.display(&s), "1.5 k");
        s.set("percentual", "1");
        assert_eq!(v.display(&s), "75.0");
        assert_eq!(substitute("".into(), r#"""":"N/A""#), "N/A");
    }
}
#[cfg(test)]
mod skin_tests {
    use super::*;
    use std::{fs, path::PathBuf};
    fn demo(name: &str) -> Engine {
        let file =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("Skins/{name}/{name}.ini"));
        Engine::open(&file, Vars::new()).unwrap()
    }
    #[test]
    fn bundled_skins() {
        let mut e = demo("Pulse");
        assert!(e.cfg.warnings.is_empty());
        assert_eq!(e.cfg.sources.len(), 2);
        assert_eq!(
            e.resolve(e.cfg.section("cpubar").unwrap()).get("barcolor"),
            "115,235,195"
        );
        assert_eq!(e.resolve(e.cfg.section("cpubar").unwrap()).get("w"), "304");
        let click = e
            .cfg
            .section("clock")
            .unwrap()
            .get("leftmouseupaction")
            .to_string();
        e.action(&click);
        assert!(e.cfg.section("clock").unwrap().yes("hidden"));
        assert!(!e.cfg.section("clock12").unwrap().yes("hidden"));
        assert_eq!(demo("Orbit").interval, Some(1000));
        assert_eq!(demo("Flow").interval, Some(500));
    }

    #[test]
    fn unicode_include_update_and_conditions() {
        let root = std::env::current_dir()
            .unwrap()
            .join(format!("target/config-{}", std::process::id()));
        let skin = root.join("Example");
        fs::create_dir_all(skin.join("@Resources")).unwrap();
        let ini = skin.join("Đồng hồ.ini");
        let source = r#"
[Rainmeter]
Update=500
[Variables]
@Include=#@#Settings.inc
[Sample]
Measure=Calc
Formula=(Counter+#Offset#)
IfCondition=(Sample>2)
IfTrueAction=[!SetOption Label Text "Xin chào"]
[Slow]
Measure=Calc
Formula=Sample*2
UpdateDivider=2
[Label]
Meter=String
MeasureName=Sample
MeasureName2=Slow
Text=%1 / %2
[Blocked]
Measure=Plugin
Plugin=Plugins\Unknown.dll
"#;
        let bytes = "\u{feff}"
            .encode_utf16()
            .chain(source.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        fs::write(&ini, bytes).unwrap();
        fs::write(skin.join("@Resources/Settings.inc"), "Offset=2").unwrap();
        fs::write(root.join("outside.inc"), "Offset=100").unwrap();
        let mut e = Engine::open(&ini, Vars::new()).unwrap();
        assert!(e.cfg.asset("../outside.inc").is_none());
        assert_eq!(e.cfg.warnings.len(), 1);
        let label = |e: &Engine| e.string(e.cfg.section("label").unwrap());
        assert_eq!(label(&e), "2 / 4");
        e.update();
        assert_eq!(label(&e), "Xin chào");
        assert_eq!(e.value("slow").unwrap().raw, 4.);
        e.update();
        assert_eq!(e.value("slow").unwrap().raw, 8.);
        assert_eq!(e.refs("[Sample:2]"), "4.00");
        fs::write(&ini, "[Variables]\n@Include=Đồng hồ.ini").unwrap();
        assert!(Config::load(&ini, Vars::new()).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn native_metrics() {
        let mut sys = Stats::default();
        sys.watch_processes();
        sys.use_cpu(1);
        sys.sample(true);
        let exe = std::env::current_exe().unwrap();
        assert_eq!(sys.process(&exe.file_name().unwrap().to_string_lossy()), 1.);
        assert!(sys.memory.ullTotalPhys > 0);
        assert!(sys.uptime > 0);
        sys.sample(true);
        assert!((0.0..=100.).contains(&sys.cpu_usage(1)));
    }
}
