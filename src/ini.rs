use crate::expr::num;
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};

pub type Vars = HashMap<String, String>;
#[derive(Clone, Default, Debug)]
pub struct Section {
    pub name: String,
    pub values: Vars,
}
impl Section {
    pub fn get(&self, key: &str) -> &str {
        self.values.get(key).map(String::as_str).unwrap_or("")
    }
    pub fn number(&self, key: &str, d: f32) -> f32 {
        num(self.get(key), d)
    }
    pub fn yes(&self, key: &str) -> bool {
        matches!(self.get(key), "1" | "true" | "True")
    }
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.values.insert(key.to_lowercase(), value.into());
    }
    pub fn resolved(&self, vars: &Vars) -> Self {
        let mut s = self.clone();
        for v in s.values.values_mut() {
            if v.contains('#') {
                *v = expand(v, vars)
            }
        }
        s
    }
}

pub fn expand(s: &str, vars: &Vars) -> String {
    let mut out = s.to_owned();
    for _ in 0..12 {
        let mut next = String::new();
        let mut rest = out.as_str();
        let mut changed = false;
        while let Some((head, t)) = rest.split_once('#') {
            next.push_str(head);
            if let Some((k, tail)) = t.split_once('#') {
                if let Some(val) = vars.get(&k.to_lowercase()) {
                    if next.len() + val.len() > 32768 {
                        return out;
                    }
                    next.push_str(val);
                    rest = tail;
                    changed = true;
                    continue;
                }
            }
            next.push('#');
            rest = t;
        }
        if !changed {
            break;
        }
        next.push_str(rest);
        if next == out || next.len() > 32768 {
            break;
        }
        out = next;
    }
    out
}

fn decode(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let le = bytes[0] == 255;
        let chars = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| {
                if le {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect::<Vec<_>>();
        return String::from_utf16_lossy(&chars);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.trim_start_matches('\u{feff}').to_string();
    }
    let mut data = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            data.as_mut_ptr(),
            data.len() as i32,
        )
    };
    String::from_utf16_lossy(&data[..n as usize])
}

pub struct Config {
    pub file: PathBuf,
    pub root: PathBuf,
    pub sections: Vec<Section>,
    pub vars: Vars,
    pub warnings: Vec<String>,
    pub sources: Vec<(PathBuf, Option<SystemTime>)>,
    remaining: usize,
    index: HashMap<String, usize>,
}

fn dir(p: &Path) -> String {
    format!("{}\\", p.display())
}
pub fn local(path: &Path) -> bool {
    let s = path.as_os_str().to_string_lossy();
    !s.starts_with(['\\', '/']) && !s.contains('\0') && !s.get(2..).unwrap_or("").contains(':')
}
pub fn canonical(p: &Path) -> Option<PathBuf> {
    if !local(p) {
        return None;
    }
    let s = fs::canonicalize(p).ok()?;
    let s = s.to_string_lossy();
    let p = PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s));
    (local(&p) && p.is_absolute()).then_some(p)
}
pub fn mtime(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).ok()?.modified().ok()
}

impl Config {
    pub fn load(path: &Path, mut vars: Vars) -> Result<Self, String> {
        let file = canonical(path)
            .ok_or_else(|| format!("Không tìm thấy tệp cục bộ\n{}", path.display()))?;
        let base = file.parent().ok_or("Đường dẫn không hợp lệ")?;
        let root = base
            .ancestors()
            .take(6)
            .find(|p| p.parent().is_some() && p.join("@Resources").is_dir())
            .unwrap_or(base)
            .to_owned();
        let skins = root.parent().unwrap_or(&root);
        for (k, v) in [
            ("@", dir(&root.join("@Resources"))),
            ("currentpath", dir(base)),
            ("rootconfigpath", dir(&root)),
            ("skinspath", dir(skins)),
            (
                "currentconfig",
                base.strip_prefix(skins)
                    .unwrap_or(base)
                    .display()
                    .to_string(),
            ),
            (
                "currentfile",
                file.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ),
            (
                "rootconfig",
                root.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ),
            ("crlf", "\n".into()),
            ("cr", "\r".into()),
            ("lf", "\n".into()),
            ("space", " ".into()),
            (
                "computername",
                std::env::var("COMPUTERNAME").unwrap_or_default(),
            ),
            ("username", std::env::var("USERNAME").unwrap_or_default()),
        ] {
            vars.insert(k.into(), v);
        }
        let mut c = Self {
            file: file.clone(),
            root,
            sections: vec![],
            vars,
            warnings: vec![],
            sources: vec![],
            remaining: 2 * 1024 * 1024,
            index: HashMap::new(),
        };
        c.parse(&file, &mut None, 0)?;
        crate::flat::apply_settings(&mut c);
        let mut style_budget = 8 * 1024 * 1024_usize;
        for i in 0..c.sections.len() {
            let names = expand(c.sections[i].get("meterstyle"), &c.vars);
            if names.is_empty() {
                continue;
            }
            let mut style = Vars::new();
            for name in names.split('|').take(16) {
                if let Some(&j) = c.index.get(&name.trim().to_lowercase()) {
                    for (k, v) in &c.sections[j].values {
                        if !matches!(k.as_str(), "meter" | "measure" | "meterstyle") {
                            style_budget = style_budget
                                .checked_sub(k.len() + v.len() + 64)
                                .ok_or("MeterStyle vượt quá 8 MiB")?;
                            style.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            style.extend(std::mem::take(&mut c.sections[i].values));
            c.sections[i].values = style;
        }
        Ok(c)
    }

    // Flat Blue supplies the smoothing measures. Interpret only the declarative
    // bar template, in memory. Do not run the Lua writer or touch its include.
    pub fn generate_bars(&mut self) -> Result<(), String> {
        let template = self
            .section("scriptfactorybars")
            .ok_or("Thiếu mẫu cột")?
            .resolved(&self.vars);
        if !template.get("value0").eq_ignore_ascii_case("bar") {
            return Ok(());
        }
        let count = template.number("number", 75.).clamp(1., 100.) as usize;
        self.sections.retain(|s| {
            !s.name
                .to_lowercase()
                .strip_prefix("meterbar")
                .is_some_and(|n| n.parse::<u16>().is_ok())
        });
        for i in 0..count {
            let mut bar = Section {
                name: format!("MeterBar{i}"),
                ..Default::default()
            };
            for n in 0..32 {
                let key = template.get(&format!("option{n}")).to_lowercase();
                if key.is_empty() {
                    break;
                }
                if !matches!(
                    key.as_str(),
                    "meter"
                        | "group"
                        | "measurename"
                        | "x"
                        | "y"
                        | "w"
                        | "h"
                        | "barorientation"
                        | "flip"
                ) {
                    continue;
                }
                let value = template
                    .get(&format!("value{n}"))
                    .replace("{%%}", &i.to_string())
                    .replace("%%", &i.to_string());
                bar.set(&key, value);
            }
            self.sections.push(bar)
        }
        self.index = self
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.to_lowercase(), i))
            .collect();
        Ok(())
    }

    // Includes and images stay inside the skin suite, also after resolving junctions.
    pub fn asset(&self, name: &str) -> Option<PathBuf> {
        let p = Path::new(name.trim_matches('"'));
        if !local(p) {
            return None;
        }
        let p = canonical(&self.file.parent()?.join(p))?;
        (p.starts_with(&self.root) && p.is_file()).then_some(p)
    }
    pub fn section(&self, key: &str) -> Option<&Section> {
        self.index.get(key).map(|i| &self.sections[*i])
    }
    pub fn global(&self) -> Section {
        self.section("rainmeter")
            .map(|s| s.resolved(&self.vars))
            .unwrap_or_default()
    }
    fn parse(
        &mut self,
        path: &Path,
        current: &mut Option<usize>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 12 || self.sources.len() >= 64 {
            return Err("Quá nhiều @Include lồng nhau".into());
        }
        self.sources.push((path.to_owned(), mtime(path)));
        let mut data = vec![];
        fs::File::open(path)
            .and_then(|f| f.take(self.remaining as u64 + 1).read_to_end(&mut data))
            .map_err(|e| e.to_string())?;
        if data.len() > self.remaining {
            return Err("Cấu hình lớn hơn 2 MiB".into());
        }
        self.remaining -= data.len();
        for row in decode(&data).lines() {
            let row = row.trim();
            if row.is_empty() || row.starts_with(';') {
                continue;
            }
            if row.len() > 32768 {
                return Err("Dòng cấu hình quá dài".into());
            }
            if let Some(name) = row.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let name = name.trim();
                if self.sections.len() > 2048 {
                    return Err("Quá nhiều section".into());
                }
                let n = *self.index.entry(name.to_lowercase()).or_insert_with(|| {
                    self.sections.push(Section {
                        name: name.to_string(),
                        ..Default::default()
                    });
                    self.sections.len() - 1
                });
                *current = Some(n);
                continue;
            }
            let Some((key, v)) = row.split_once('=') else {
                continue;
            };
            let key = key.trim().to_lowercase();
            let v = v.trim();
            if key.starts_with("@include") {
                let name = expand(v, &self.vars);
                if let Some(p) = self.asset(&name) {
                    self.parse(&p, current, depth + 1)?;
                } else if self.warnings.len() < 32 {
                    self.warnings
                        .push(format!("Thiếu hoặc ngoài thư mục skin: {name}"))
                }
                continue;
            }
            if let Some(i) = *current {
                let section = &mut self.sections[i];
                let value = if key == "substitute" || v.contains("\":\"") {
                    v
                } else {
                    v.strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(v)
                };
                if section.name.eq_ignore_ascii_case("variables") {
                    self.vars.insert(key.clone(), value.to_string());
                }
                section.set(&key, value);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodings() {
        assert_eq!(decode(&[255, 254, 0x41, 0]), "A");
        assert_eq!(decode(&[254, 255, 0, 0x41]), "A");
        assert_eq!(decode("\u{feff}Việt Nam".as_bytes()), "Việt Nam");
    }
    #[test]
    fn var() {
        let v = Vars::from([
            ("a".into(), "#b#".into()),
            ("b".into(), "12".into()),
            ("loop".into(), "#loop#".into()),
        ]);
        assert_eq!(expand("#A#:#B# #loop#", &v), "12:12 #loop#");
    }
}
