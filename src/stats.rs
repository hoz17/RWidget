use crate::{ini::Section, wide};
use std::{
    collections::HashMap,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::*,
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Storage::FileSystem::*,
    System::{
        Diagnostics::ToolHelp::*, Performance::*, Power::*, SystemInformation::*,
        Threading::GetSystemTimes, Time::*, WindowsProgramming::*,
    },
};

type NetworkCounters = HashMap<u32, (u64, u64)>;

#[derive(Default)]
struct Cores {
    query: isize,
    counters: HashMap<u32, isize>,
}
impl Cores {
    fn register(&mut self, processor: u32) -> bool {
        if self.counters.contains_key(&processor) {
            return true;
        }
        if processor == 0 || processor > 256 {
            return false;
        }
        unsafe {
            if self.query == 0 && PdhOpenQueryW(null(), 0, &mut self.query) != 0 {
                return false;
            }
            let path = wide(&format!(r"\Processor({})\% Processor Time", processor - 1));
            let mut counter = 0;
            if PdhAddEnglishCounterW(self.query, path.as_ptr(), 0, &mut counter) != 0 {
                return false;
            }
            self.counters.insert(processor, counter);
            true
        }
    }
    fn read(&self, processor: u32) -> f64 {
        let Some(&counter) = self.counters.get(&processor) else {
            return 0.;
        };
        unsafe {
            let mut value = zeroed();
            if PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, null_mut(), &mut value) == 0
                && value.CStatus <= 1
            {
                value.Anonymous.doubleValue.clamp(0., 100.)
            } else {
                0.
            }
        }
    }
}
impl Drop for Cores {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}
pub struct Stats {
    cores: Cores,
    processes: Option<std::collections::HashSet<String>>,
    cpu_prev: Option<(u64, u64)>,
    net_prev: Option<(Instant, NetworkCounters)>,
    pub cpu: f64,
    pub net: (f64, f64),
    pub memory: MEMORYSTATUSEX,
    pub power: SYSTEM_POWER_STATUS,
    pub uptime: u64,
    pub clock: SYSTEMTIME,
}
fn ticks(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}
impl Default for Stats {
    fn default() -> Self {
        Self {
            cores: Cores::default(),
            processes: None,
            cpu_prev: None,
            net_prev: None,
            cpu: 0.,
            net: (0., 0.),
            memory: unsafe { zeroed() },
            power: unsafe { zeroed() },
            uptime: 0,
            clock: unsafe { zeroed() },
        }
    }
}
impl Stats {
    pub fn use_cpu(&mut self, processor: u32) -> bool {
        self.cores.register(processor)
    }
    pub fn cpu_usage(&self, n: u32) -> f64 {
        if n == 0 {
            self.cpu
        } else {
            self.cores.read(n)
        }
    }
    pub fn watch_processes(&mut self) {
        self.processes = Some(Default::default())
    }
    pub fn process(&self, name: &str) -> f64 {
        if self
            .processes
            .as_ref()
            .is_some_and(|p| p.contains(&name.to_lowercase()))
        {
            1.
        } else {
            -1.
        }
    }
    fn sample_processes(&mut self) {
        let Some(names) = &mut self.processes else {
            return;
        };
        names.clear();
        unsafe {
            let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if handle == INVALID_HANDLE_VALUE {
                return;
            }
            let mut p = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..zeroed()
            };
            let mut ok = Process32FirstW(handle, &mut p);
            while ok != 0 {
                let len = p
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(p.szExeFile.len());
                names.insert(String::from_utf16_lossy(&p.szExeFile[..len]).to_lowercase());
                ok = Process32NextW(handle, &mut p);
            }
            CloseHandle(handle);
        }
    }
    pub fn sample(&mut self, network: bool) {
        self.sample_processes();
        if self.cores.query != 0 {
            unsafe {
                PdhCollectQueryData(self.cores.query);
            }
        }

        unsafe {
            GetLocalTime(&mut self.clock);
            self.uptime = GetTickCount64() / 1000;
            self.memory.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            GlobalMemoryStatusEx(&mut self.memory);
            GetSystemPowerStatus(&mut self.power);
            let (mut idle, mut kernel, mut user) = (zeroed(), zeroed(), zeroed());
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let (idle, total) = (ticks(idle), ticks(kernel) + ticks(user));
                if let Some((i, t)) = self.cpu_prev.replace((idle, total)) {
                    if total > t {
                        self.cpu = (100.
                            - 100. * (idle.saturating_sub(i)) as f64 / (total - t) as f64)
                            .clamp(0., 100.)
                    }
                }
            }
            if network {
                self.network()
            }
        }
    }
    fn network(&mut self) {
        let now = Instant::now();
        let mut current = HashMap::new();
        unsafe {
            let mut table = null_mut();
            if GetIfTable2(&mut table) != 0 || table.is_null() {
                return;
            }
            let rows =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for r in rows {
                if r.OperStatus == IfOperStatusUp
                    && matches!(
                        r.Type,
                        IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211 | IF_TYPE_PPP
                    )
                {
                    current.insert(r.InterfaceIndex, (r.InOctets, r.OutOctets));
                }
            }
            FreeMibTable(table.cast());
        }
        self.net = (0., 0.);
        if let Some((time, prev)) = &self.net_prev {
            let seconds = now.duration_since(*time).as_secs_f64().max(0.001);
            for (id, (rx, tx)) in &current {
                if let Some((old_rx, old_tx)) = prev.get(id) {
                    self.net.0 += rx.saturating_sub(*old_rx) as f64 / seconds;
                    self.net.1 += tx.saturating_sub(*old_tx) as f64 / seconds;
                }
            }
        }
        self.net_prev = Some((now, current));
    }
}
pub fn disk(s: &Section) -> (f64, f64, Option<String>) {
    let drive = s
        .get("drive")
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)
        .unwrap_or('C');
    let root = wide(&format!("{drive}:\\"));
    let (mut free, mut total) = (0, 0);
    unsafe {
        let kind = GetDriveTypeW(root.as_ptr());
        if s.yes("type") {
            return (kind as f64, 6., None);
        }
        if kind != DRIVE_FIXED && !(kind == DRIVE_REMOVABLE && s.get("ignoreremovable") == "0") {
            return (0., 1., None);
        }
        if s.yes("label") {
            let mut buf = [0; 256];
            GetVolumeInformationW(
                root.as_ptr(),
                buf.as_mut_ptr(),
                256,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            );
            return (
                0.,
                1.,
                Some(String::from_utf16_lossy(&buf).trim_matches('\0').into()),
            );
        }
        GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut());
    }
    (
        if s.yes("total") { total } else { free } as f64,
        total as f64,
        None,
    )
}

fn formatted(t: &SYSTEMTIME, fmt: &str, date: bool) -> String {
    let mut buf = [0; 256];
    let fmt = wide(fmt);
    let pattern = if fmt.len() == 1 { null() } else { fmt.as_ptr() };
    let n = unsafe {
        if date {
            GetDateFormatW(LOCALE_USER_DEFAULT, 0, t, pattern, buf.as_mut_ptr(), 256)
        } else {
            GetTimeFormatW(LOCALE_USER_DEFAULT, 0, t, pattern, buf.as_mut_ptr(), 256)
        }
    };
    String::from_utf16_lossy(&buf[..(n - 1).max(0) as usize])
}
fn time_text(t: &SYSTEMTIME, pattern: &str) -> String {
    let mut chars = pattern.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut token = chars.next().unwrap_or('%');
        let mut pad = 2;
        if token == '#' || token == '-' {
            pad = 1;
            token = chars.next().unwrap_or('%')
        }
        let hour = t.wHour;
        let hour12 = if hour.is_multiple_of(12) {
            12
        } else {
            hour % 12
        };
        let s = match token {
            'A' => formatted(t, "dddd", true),
            'a' => formatted(t, "ddd", true),
            'B' => formatted(t, "MMMM", true),
            'b' | 'h' => formatted(t, "MMM", true),
            'x' => formatted(t, "", true),
            'X' => formatted(t, "", false),
            'p' => formatted(t, "tt", false),
            'P' => formatted(t, "tt", false).to_lowercase(),
            'Y' => t.wYear.to_string(),
            'y' => format!("{:02}", t.wYear % 100),
            'm' => format!("{:0pad$}", t.wMonth),
            'd' => format!("{:0pad$}", t.wDay),
            'w' => t.wDayOfWeek.to_string(),
            'u' => ((t.wDayOfWeek + 6) % 7 + 1).to_string(),
            'H' => format!("{hour:0pad$}"),
            'I' => format!("{hour12:0pad$}"),
            'M' => format!("{:0pad$}", t.wMinute),
            'S' => format!("{:0pad$}", t.wSecond),
            'R' => format!("{hour:02}:{:02}", t.wMinute),
            'T' => format!("{hour:02}:{:02}:{:02}", t.wMinute, t.wSecond),
            'F' => format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay),
            'f' => format!("{:03}", t.wMilliseconds),
            '%' => "%".into(),
            _ => format!("%{token}"),
        };
        out.push_str(&s);
        if out.len() > 32768 {
            break;
        }
    }
    out
}
pub fn clock(local: &SYSTEMTIME, s: &Section) -> (f64, f64, Option<String>) {
    let mut t = *local;
    let mut ft: FILETIME = unsafe { zeroed() };
    unsafe { SystemTimeToFileTime(&t, &mut ft) };
    let mut stamp = ticks(ft) / 10_000_000;
    if let Ok(zone) = s.get("timezone").parse::<f64>() {
        unsafe { GetSystemTimeAsFileTime(&mut ft) };
        stamp =
            (ticks(ft) / 10_000_000).saturating_add_signed((zone.clamp(-24., 24.) * 3600.) as i64);
    }
    if let Ok(n) = s.get("timestamp").parse::<u64>() {
        stamp = n.min(265046774399)
    }
    let ticks = stamp * 10_000_000;
    ft.dwLowDateTime = ticks as u32;
    ft.dwHighDateTime = (ticks >> 32) as u32;
    unsafe { FileTimeToSystemTime(&ft, &mut t) };
    let text = match s.get("format") {
        "" => format!("{} {}", formatted(&t, "", true), formatted(&t, "", false)),
        "locale-time" => formatted(&t, "", false),
        "locale-date" => formatted(&t, "", true),
        x => time_text(&t, x),
    };
    (stamp as f64, 86400., Some(text))
}
pub fn uptime(seconds: u64, fmt: &str) -> String {
    let mut out = if fmt.is_empty() {
        "%4!i!d %3!02i!:%2!02i!:%1!02i!".to_owned()
    } else {
        fmt.to_owned()
    };
    let hours = if out.contains("%4") {
        seconds / 3600 % 24
    } else {
        seconds / 3600
    };
    for (i, x) in [seconds % 60, seconds / 60 % 60, hours, seconds / 86400]
        .into_iter()
        .enumerate()
    {
        let k = i + 1;
        for suffix in ["i", "d", "u"] {
            out = out
                .replace(&format!("%{k}!02{suffix}!"), &format!("{x:02}"))
                .replace(&format!("%{k}!{suffix}!"), &x.to_string())
        }
        out = out.replace(&format!("%{k}"), &x.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_codes() {
        let mut t: SYSTEMTIME = unsafe { zeroed() };
        t.wYear = 2026;
        t.wMonth = 3;
        t.wDay = 7;
        t.wMinute = 6;
        assert_eq!(time_text(&t, "%#I:%M %% %d/%m/%Y"), "12:06 % 07/03/2026");
        assert_eq!(uptime(90061, "%4!i!d %3!02i!:%2!02i!"), "1d 01:01");
    }
}
