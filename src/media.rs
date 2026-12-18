//! Read metadata from the current Windows media session off the UI thread.
//! Player commands are sent only from direct user input.
use crate::ini::Section;
use std::{
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::WinRT::*,
};
use windows_sys::Win32::NetworkManagement::WiFi::*;

#[derive(Default)]
pub struct Wifi {
    ssid: String,
    quality: u32,
    auth: String,
    rx: u32,
    tx: u32,
}
impl Wifi {
    pub fn current() -> Self {
        let mut info = Self::default();
        unsafe {
            let mut handle = null_mut();
            let mut version = 0;
            if WlanOpenHandle(2, null(), &mut version, &mut handle) != 0 {
                return info;
            }
            let mut list = null_mut();
            if WlanEnumInterfaces(handle, null(), &mut list) == 0 && !list.is_null() {
                let interfaces = std::slice::from_raw_parts(
                    (*list).InterfaceInfo.as_ptr(),
                    (*list).dwNumberOfItems as usize,
                );
                for i in interfaces {
                    if i.isState != wlan_interface_state_connected {
                        continue;
                    }
                    let mut size = 0;
                    let mut data = null_mut();
                    if WlanQueryInterface(
                        handle,
                        &i.InterfaceGuid,
                        wlan_intf_opcode_current_connection,
                        null(),
                        &mut size,
                        &mut data,
                        null_mut(),
                    ) != 0
                        || data.is_null()
                    {
                        continue;
                    }
                    if size as usize >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
                        let c = &*data.cast::<WLAN_CONNECTION_ATTRIBUTES>();
                        let a = c.wlanAssociationAttributes;
                        info.quality = a.wlanSignalQuality.min(100);
                        info.ssid = String::from_utf8_lossy(
                            &a.dot11Ssid.ucSSID[..a.dot11Ssid.uSSIDLength.min(32) as usize],
                        )
                        .into_owned();
                        info.auth = match c.wlanSecurityAttributes.dot11AuthAlgorithm {
                            1 => "Open",
                            2 => "Shared",
                            3 => "WPA",
                            4 => "WPA-PSK",
                            6 => "WPA2",
                            7 => "WPA2-PSK",
                            8..=11 => "WPA3",
                            _ => "",
                        }
                        .to_string();
                        info.rx = a.ulRxRate;
                        info.tx = a.ulTxRate;
                    }
                    WlanFreeMemory(data);
                    break;
                }
                WlanFreeMemory(list.cast());
            }
            WlanCloseHandle(handle, null());
        }
        info
    }
    pub fn value(&self, s: &Section) -> (f64, f64, Option<String>) {
        match s.get("wifiinfotype").to_lowercase().as_str() {
            "ssid" | "auth" if self.ssid.is_empty() => (-1., 1., Some("-1".into())),
            "ssid" => (0., 1., Some(self.ssid.clone())),
            "auth" => (0., 1., Some(self.auth.clone())),
            "txrate" => (self.tx as f64, 0., None),
            "rxrate" => (self.rx as f64, 0., None),
            _ => (self.quality as f64, 100., None),
        }
    }
}

#[derive(Clone, Default)]
struct Song {
    title: String,
    artist: String,
    album: String,
    genre: String,
    number: i32,
    position: f64,
    duration: f64,
    state: u8,
    active: bool,
}
impl Song {
    fn session(
        m: &Manager,
        preferred: &str,
    ) -> windows::core::Result<windows::Media::Control::GlobalSystemMediaTransportControlsSession>
    {
        if !preferred.is_empty() {
            if let Ok(list) = m.GetSessions() {
                for i in 0..list.Size()?.min(100) {
                    let session = list.GetAt(i)?;
                    let app = session.SourceAppUserModelId()?.to_string().to_lowercase();
                    if app.contains(preferred) {
                        return Ok(session);
                    }
                }
            }
        }
        m.GetCurrentSession()
    }
    fn query(m: &Manager, preferred: &str) -> windows::core::Result<Self> {
        let session = Self::session(m, preferred)?;
        let meta = session.TryGetMediaPropertiesAsync()?.get()?;
        let mut s = Self {
            title: meta.Title().unwrap_or_default().to_string(),
            artist: meta.Artist().unwrap_or_default().to_string(),
            album: meta.AlbumTitle().unwrap_or_default().to_string(),
            number: meta.TrackNumber().unwrap_or_default(),
            genre: meta
                .Genres()
                .and_then(|g| g.GetAt(0))
                .unwrap_or_default()
                .to_string(),
            state: match session.GetPlaybackInfo()?.PlaybackStatus()? {
                Status::Playing => 1,
                Status::Paused => 2,
                _ => 0,
            },
            active: true,
            ..Default::default()
        };
        if let Ok(t) = session.GetTimelineProperties() {
            s.duration = (t.EndTime()?.Duration as f64 / 1e7).max(0.);
            s.position = (t.Position()?.Duration as f64 / 1e7).max(0.);
            if s.state == 1 {
                if let Ok(last) = t.LastUpdatedTime() {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs_f64()
                        + 11644473600.;
                    s.position += (now - last.UniversalTime as f64 / 1e7).clamp(0., s.duration)
                }
            }
            if s.duration > 0. {
                s.position = s.position.min(s.duration)
            }
        }
        Ok(s)
    }
    fn send(&self, m: &Manager, cmd: &str, preferred: &str) -> windows::core::Result<()> {
        let session = Self::session(m, preferred)?;
        let mut words = cmd.split_whitespace();
        let operation = match words.next().unwrap_or("").to_lowercase().as_str() {
            "play" => session.TryPlayAsync()?,
            "pause" => session.TryPauseAsync()?,
            "playpause" | "toggleplay" => session.TryTogglePlayPauseAsync()?,
            "stop" => session.TryStopAsync()?,
            "next" => session.TrySkipNextAsync()?,
            "previous" => session.TrySkipPreviousAsync()?,
            "setposition" if self.duration > 0. => {
                let arg = words.next().unwrap_or("");
                let Ok(n) = arg.parse::<f64>() else {
                    return Ok(());
                };
                if !n.is_finite() {
                    return Ok(());
                }
                let start = if arg.starts_with(['+', '-']) {
                    self.position
                } else {
                    0.
                };
                let seconds = (start + self.duration * n / 100.).clamp(0., self.duration);
                session.TryChangePlaybackPositionAsync((seconds * 1e7) as i64)?
            }
            _ => return Ok(()),
        };
        operation.get()?;
        Ok(())
    }
    fn read(&self, s: &Section) -> (f64, f64, Option<String>) {
        let text = match s.get("playertype").to_ascii_lowercase().as_str() {
            "artist" => self.artist.clone(),
            "album" => self.album.clone(),
            "genre" => self.genre.clone(),
            "number" => return (self.number as f64, 0., None),
            "title" => self.title.clone(),
            "position" | "duration" => {
                let seconds = if s.get("playertype").eq_ignore_ascii_case("duration") {
                    self.duration
                } else {
                    self.position
                };
                let total = seconds as u64;
                let h = total / 3600;
                let m = total / 60 % 60;
                let sec = total % 60;
                let txt = if h > 0 {
                    format!("{h}:{m:02}:{sec:02}")
                } else if s.yes("disableleadingzero") {
                    format!("{m}:{sec:02}")
                } else {
                    format!("{m:02}:{sec:02}")
                };
                return (seconds, self.duration.max(1.), Some(txt));
            }
            "state" => return (self.state as f64, 2., None),
            "status" => return (self.active as u8 as f64, 1., None),
            "progress" => {
                return (
                    if self.duration > 0. {
                        100. * self.position / self.duration
                    } else {
                        0.
                    },
                    100.,
                    None,
                )
            }
            _ => String::new(),
        };
        (0., 1., Some(text))
    }
}

pub struct Player {
    song: Song,
    rx: Receiver<Song>,
    tx: SyncSender<String>,
    last: Option<Instant>,
}
impl Player {
    pub fn new(preferred: String) -> Self {
        let (tx, commands) = mpsc::sync_channel::<String>(4);
        let (songs, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                return;
            }
            let mut manager = None;
            let mut song = Song::default();
            while let Ok(cmd) = commands.recv() {
                if manager.is_none() {
                    manager = Manager::RequestAsync().and_then(|op| op.get()).ok()
                }
                if let Some(m) = &manager {
                    if !cmd.is_empty() {
                        let _ = song.send(m, &cmd, &preferred);
                    }
                    song = Song::query(m, &preferred).unwrap_or_default();
                    if songs.send(song.clone()).is_err() {
                        break;
                    }
                }
            }
            drop(manager);
            unsafe { RoUninitialize() }
        });
        Self {
            song: Song::default(),
            tx,
            rx,
            last: None,
        }
    }
    pub fn poll(&mut self) {
        if let Ok(s) = self.rx.try_recv() {
            self.song = s
        }
        if self
            .last
            .is_none_or(|t| t.elapsed() > Duration::from_millis(900))
        {
            let _ = self.tx.try_send(String::new());
            self.last = Some(Instant::now())
        }
    }
    pub fn command(&self, cmd: &str) {
        let _ = self.tx.try_send(cmd.into());
    }
    pub fn value(&self, s: &Section) -> (f64, f64, Option<String>) {
        self.song.read(s)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn song_fields() {
        let mut section = Section::default();
        let song = Song {
            position: 74.,
            duration: 148.,
            ..Default::default()
        };
        section.set("playertype", "Position");
        assert_eq!(song.read(&section).2.as_deref(), Some("01:14"));
        section.set("playertype", "Progress");
        assert_eq!(song.read(&section).0, 50.);
    }
}
