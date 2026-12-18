//! Adapter for the retired wxdata endpoint used by Flat Blue 1.2f.
//! Never send a URL or other data provided by a skin to the network.
use crate::{ini::Section, wide};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
use windows::Data::Json::JsonObject;
use windows_sys::Win32::Networking::WinHttp::*;

pub const CITIES: [(&str, &str, &str); 4] = [
    ("Hà Nội", "21.0285", "105.8542"),
    ("TP. Hồ Chí Minh", "10.7769", "106.7009"),
    ("Đà Nẵng", "16.0544", "108.2022"),
    ("New York", "40.7128", "-74.0060"),
];
static CITY: AtomicUsize = AtomicUsize::new(0);
pub fn set_city(n: usize) {
    CITY.store(n.min(CITIES.len() - 1), Ordering::Relaxed)
}
pub fn city() -> usize {
    CITY.load(Ordering::Relaxed)
}
pub fn label() -> &'static str {
    CITIES[city()].0
}
struct Handle(*mut c_void);
impl Handle {
    fn new(h: *mut c_void) -> Result<Self, String> {
        if h.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(Self(h))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn check(v: i32) -> Result<(), String> {
    if v == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}
fn fetch(index: usize) -> Result<Observation, String> {
    let (_, lat, lon) = CITIES[index];
    let path = format!(
        "/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,is_day"
    );
    let mut bytes = vec![];
    unsafe {
        let session = Handle::new(WinHttpOpen(
            wide(concat!("RWidget/", env!("CARGO_PKG_VERSION"))).as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(session.0, 4000, 4000, 5000, 7000))?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            wide("api.open-meteo.com").as_ptr(),
            443,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(&path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        check(WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&policy as *const u32).cast(),
            4,
        ))?;
        check(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, null_mut()))?;
        let mut code = 0u32;
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut code as *mut u32).cast(),
            &mut 4,
            null_mut(),
        ))?;
        if code != 200 {
            return Err(format!("HTTP {code}"));
        }
        loop {
            let mut buf = [0u8; 4096];
            let mut count = 0;
            check(WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                4096,
                &mut count,
            ))?;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..count as usize]);
            if bytes.len() > 65536 {
                return Err("Phản hồi quá lớn".into());
            }
        }
    }
    let _com = crate::audio::Apartment::enter().map_err(|e| e.to_string())?;
    Observation::parse(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
struct Observation {
    celsius: f64,
    icon: u8,
}
impl Observation {
    fn parse(json: &str) -> windows::core::Result<Self> {
        let now = JsonObject::Parse(&json.into())?.GetNamedObject(&"current".into())?;
        let celsius = now.GetNamedNumber(&"temperature_2m".into())?;
        let day = now.GetNamedNumber(&"is_day".into())? > 0.;
        let icon = match now.GetNamedNumber(&"weather_code".into())? as i32 {
            0 => {
                if day {
                    32
                } else {
                    31
                }
            }
            1 => {
                if day {
                    34
                } else {
                    33
                }
            }
            2 => {
                if day {
                    30
                } else {
                    29
                }
            }
            3 => 26,
            45 | 48 => 20,
            51..=57 => 9,
            61..=65 => 12,
            66 | 67 => 10,
            71..=77 | 85 | 86 => 16,
            80..=82 => {
                if day {
                    39
                } else {
                    45
                }
            }
            95..=99 => 4,
            _ => 44,
        };
        Ok(Self { celsius, icon })
    }
}
pub struct Weather {
    city: usize,
    next: Instant,
    reading: Option<Observation>,
    pending: Option<Receiver<Result<Observation, String>>>,
    pub error: Option<String>,
    fahrenheit: bool,
}
impl Weather {
    pub fn new(fahrenheit: bool) -> Self {
        Self {
            city: city(),
            next: Instant::now(),
            reading: None,
            pending: None,
            error: None,
            fahrenheit,
        }
    }
    pub fn poll(&mut self) {
        if self.city != city() {
            *self = Self::new(self.fahrenheit)
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(ob)) => {
                    self.reading = Some(ob);
                    self.error = None;
                    self.next = Instant::now() + Duration::from_secs(900);
                }
                Ok(Err(e)) => {
                    self.error = Some(e);
                    self.next = Instant::now() + Duration::from_secs(120);
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => {
                    self.next = Instant::now() + Duration::from_secs(120);
                }
            }
            self.pending = None;
        }
        if Instant::now() >= self.next {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let index = self.city;
            std::thread::spawn(move || {
                let _ = tx.send(fetch(index));
            });
        }
    }
    pub fn value(&self, s: &Section) -> (f64, f64, Option<String>) {
        match s.get("stringindex") {
            "17" => {
                if let Some(ob) = &self.reading {
                    let t = if self.fahrenheit {
                        ob.celsius * 1.8 + 32.
                    } else {
                        ob.celsius
                    };
                    (t, 100., Some(format!("{t:.0}")))
                } else {
                    (0., 100., Some("--".into()))
                }
            }
            "20" => (
                0.,
                1.,
                Some(
                    self.reading
                        .as_ref()
                        .map_or_else(|| "na".into(), |ob| format!("{:02}", ob.icon)),
                ),
            ),
            _ => (0., 1., Some(label().into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_weather() {
        let _com = crate::audio::Apartment::enter().unwrap();
        let ob = Observation::parse(
            r#"{"current":{"temperature_2m":20.7,"weather_code":3,"is_day":1}}"#,
        )
        .unwrap();
        assert_eq!(ob.icon, 26);
        assert_eq!(ob.celsius, 20.7);
        assert!(Observation::parse("{}").is_err());
    }
    #[test]
    #[ignore = "Requires access to the Open-Meteo API"]
    fn hanoi_live() {
        let obs = fetch(0).unwrap();
        assert!((-60.0..60.).contains(&obs.celsius));
        println!("Hanoi {:.1} C, icon {}", obs.celsius, obs.icon)
    }
}
