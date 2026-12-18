//! Output-only WASAPI capture. The window thread drains the shared-mode
//! stream on each update. Only the most recent FFT window stays in memory.
use crate::ini::Section;
use std::{
    ptr::null,
    time::{Duration, Instant},
};
use windows::{
    core::Result,
    Win32::{
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        System::Com::*,
    },
};

pub struct Apartment;
impl Apartment {
    pub fn enter() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn device() -> Result<IMMDevice> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eMultimedia)
    }
}

fn endpoint() -> Result<IAudioEndpointVolume> {
    unsafe { device()?.Activate(CLSCTX_ALL, None) }
}
pub fn volume() -> Result<f64> {
    let v = endpoint()?;
    unsafe {
        if v.GetMute()?.as_bool() {
            Ok(-1.)
        } else {
            Ok((v.GetMasterVolumeLevelScalar()? as f64 * 100.).round())
        }
    }
}
pub fn change_volume(command: &str) -> Result<()> {
    let mut words = command.split_whitespace();
    let op = words.next().unwrap_or("").to_ascii_lowercase();
    let v = endpoint()?;
    unsafe {
        match op.as_str() {
            "togglemute" => v.SetMute(!v.GetMute()?.as_bool(), null())?,
            "mute" | "unmute" => v.SetMute(op == "mute", null())?,
            "changevolume" | "setvolume" => {
                if let Some(amount) = words
                    .next()
                    .and_then(|x| x.parse::<f32>().ok())
                    .filter(|x| x.is_finite())
                {
                    let base = if op == "changevolume" {
                        v.GetMasterVolumeLevelScalar()?
                    } else {
                        0.
                    };
                    v.SetMasterVolumeLevelScalar((base + amount / 100.).clamp(0., 1.), null())?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

struct Stream {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    channels: usize,
    rate: u32,
    width: usize,
    float: bool,
}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
impl Stream {
    fn open() -> Result<Self> {
        unsafe {
            let client: IAudioClient = device()?.Activate(CLSCTX_ALL, None)?;
            let fmt = client.GetMixFormat()?;
            let f = fmt.read_unaligned();
            let tag = if f.wFormatTag == 0xfffe && f.cbSize >= 22 {
                let ext = fmt.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned();
                ext.SubFormat.data1 as u16
            } else {
                f.wFormatTag
            };
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000,
                0,
                fmt,
                None,
            );
            CoTaskMemFree(Some(fmt.cast()));
            init?;
            if !matches!((tag, f.wBitsPerSample), (3, 32) | (1, 16 | 24 | 32))
                || f.nChannels == 0
                || f.nBlockAlign as usize != f.nChannels as usize * (f.wBitsPerSample as usize / 8)
            {
                return Err(windows::Win32::Foundation::E_INVALIDARG.into());
            }
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self {
                capture,
                client,
                channels: f.nChannels as usize,
                rate: f.nSamplesPerSec,
                width: f.wBitsPerSample as usize / 8,
                float: tag == 3,
            })
        }
    }
    fn drain(&self, fft: &mut Spectrum) -> Result<usize> {
        let mut count = 0;
        unsafe {
            for _ in 0..40 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let stride = self.width * self.channels;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    for _ in 0..frames {
                        fft.push(0.)
                    }
                } else {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * stride);
                    for frame in bytes.chunks_exact(stride) {
                        let mut sum = 0.;
                        for s in frame.chunks_exact(self.width) {
                            sum += match (self.width, self.float) {
                                (4, true) => f32::from_le_bytes(s.try_into().unwrap()),
                                (4, false) => {
                                    i32::from_le_bytes(s.try_into().unwrap()) as f32 / 2147483648.
                                }
                                (3, _) => {
                                    i32::from_le_bytes([0, s[0], s[1], s[2]]) as f32 / 2147483648.
                                }
                                _ => i16::from_le_bytes(s.try_into().unwrap()) as f32 / 32768.,
                            };
                        }
                        fft.push((sum / self.channels as f32).clamp(-1., 1.))
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
                count += frames as usize;
            }
        }
        Ok(count)
    }
}

pub struct Analyzer {
    stream: Option<Stream>,
    retry: Instant,
    last_data: Instant,
    last: Instant,
    pub spectrum: Spectrum,
    pub error: Option<String>,
}
impl Analyzer {
    pub fn new(s: &Section) -> Self {
        let now = Instant::now();
        Self {
            stream: None,
            retry: now,
            last: now,
            last_data: now,
            spectrum: Spectrum::new(s),
            error: None,
        }
    }
    pub fn pause(&mut self) {
        self.stream = None;
        self.spectrum.silence(5000.)
    }
    pub fn update(&mut self) {
        let now = Instant::now();
        let ms = now.duration_since(self.last).as_secs_f32() * 1000.;
        self.last = now;
        if self.stream.is_none() && now >= self.retry {
            match Stream::open() {
                Ok(stream) => {
                    self.stream = Some(stream);
                    self.error = None;
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.retry = now + Duration::from_secs(5);
                }
            }
        }
        if let Some(stream) = &self.stream {
            match stream.drain(&mut self.spectrum) {
                Ok(n) if n > 0 => {
                    self.last_data = now;
                    if self.spectrum.samples.iter().all(|&v| v.abs() < 1e-7) {
                        self.spectrum.silence(ms)
                    } else {
                        self.spectrum.transform(stream.rate, ms);
                    }
                    return;
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.stream = None;
                    self.retry = now + Duration::from_secs(2);
                }
                _ => {}
            }
        }
        if now.duration_since(self.last_data) > Duration::from_millis(60) {
            self.spectrum.silence(ms)
        }
    }
}
pub struct Spectrum {
    samples: Vec<f32>,
    index: usize,
    window: Vec<f32>,
    bins: Vec<(f32, f32)>,
    roots: Vec<(f32, f32)>,
    bands: Vec<f32>,
    low: f32,
    high: f32,
    sensitivity: f32,
    attack: f32,
    decay: f32,
    peak: f32,
    rms: f32,
}
impl Spectrum {
    fn new(s: &Section) -> Self {
        let n = (s.number("fftsize", 2048.).clamp(128., 16384.) as usize).next_power_of_two();
        let bands = s.number("bands", 64.).clamp(1., 512.) as usize;
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
            .collect();
        // Store one table per FFT stage, in butterfly order. The table is
        // shared by every block of that size and reused for the whole stream.
        let mut roots = Vec::with_capacity(n - 1);
        let mut half = 1;
        while half < n {
            for i in 0..half {
                let (sin, cos) = (-std::f32::consts::PI * i as f32 / half as f32).sin_cos();
                roots.push((cos, sin));
            }
            half *= 2;
        }
        Self {
            roots,
            samples: vec![0.; n],
            index: 0,
            window,
            bins: vec![(0., 0.); n],
            bands: vec![0.; bands],
            low: s.number("freqmin", 20.).max(1.),
            high: s.number("freqmax", 20000.).max(10.),
            sensitivity: s.number("sensitivity", 35.).clamp(1., 120.),
            attack: s.number("fftattack", 40.).max(1.),
            decay: s.number("fftdecay", 120.).max(1.),
            peak: 0.,
            rms: 0.,
        }
    }
    fn push(&mut self, x: f32) {
        self.samples[self.index] = if x.is_finite() { x } else { 0. };
        self.index = (self.index + 1) & (self.samples.len() - 1);
    }
    fn silence(&mut self, ms: f32) {
        let fade = (-ms * 3. / self.decay).exp();
        for v in &mut self.bands {
            *v *= fade
        }
        self.peak *= fade;
        self.rms *= fade;
        self.samples.fill(0.);
    }
    pub fn quiet(&self) -> bool {
        self.bands.iter().all(|&amplitude| amplitude < 1e-6)
    }
    fn transform(&mut self, rate: u32, ms: f32) {
        // In-place radix-2 FFT on the latest N samples with a Hann window.
        let n = self.bins.len();
        let shift = usize::BITS - n.trailing_zeros();
        self.peak = 0.;
        self.rms = 0.;
        for i in 0..n {
            let x = self.samples[(i + self.index) & (n - 1)];
            self.peak = self.peak.max(x.abs());
            self.rms += x * x;
            self.bins[i.reverse_bits() >> shift] = (x * self.window[i], 0.);
        }
        self.rms = (self.rms / n as f32).sqrt();
        let mut len = 2;
        while len <= n {
            let roots = &self.roots[len / 2 - 1..len - 1];
            for chunk in self.bins.chunks_exact_mut(len) {
                let (a, b) = chunk.split_at_mut(len / 2);
                for ((p, q), &(re, im)) in a.iter_mut().zip(b).zip(roots) {
                    let (r, t) = (re * q.0 - im * q.1, im * q.0 + re * q.1);
                    *q = (p.0 - r, p.1 - t);
                    *p = (p.0 + r, p.1 + t);
                }
            }
            len *= 2
        }
        let hz = rate as f32 / n as f32;
        let ratio = (self.high / self.low)
            .max(1.)
            .powf(1. / self.bands.len() as f32);
        let attack = 1. - (-3. * ms / self.attack).exp();
        let decay = 1. - (-3. * ms / self.decay).exp();
        let mut lo = self.low;
        for v in &mut self.bands {
            let hi = lo * ratio;
            let first = ((lo / hz).round() as usize).clamp(1, n / 2 - 1);
            let end = ((hi / hz).round() as usize).clamp(first + 1, n / 2);
            let power = self.bins[first..end]
                .iter()
                .map(|(r, i)| r * r + i * i)
                .fold(0., f32::max);
            let db = 20. * (power.sqrt() * 4. / n as f32).max(1e-9).log10();
            let target = ((db + self.sensitivity + 36.) / (self.sensitivity + 20.)).clamp(0., 1.);
            *v += (target - *v) * if target > *v { attack } else { decay };
            lo = hi;
        }
    }
    pub fn band(&self, index: usize) -> f32 {
        self.bands.get(index).copied().unwrap_or(0.)
    }
    pub fn read(&self, s: &Section) -> f64 {
        (match s.get("type").to_ascii_lowercase().as_str() {
            "band" => self.band(s.number("bandidx", 0.) as usize),
            "peak" => self.peak,
            _ => self.rms,
        }) as f64
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tone_and_decay() {
        let mut s = Section::default();
        s.set("fftsize", "3072");
        s.set("bands", "76");
        let mut fft = Spectrum::new(&s);
        assert!(fft.quiet());
        for i in 0..4096 {
            fft.push(0.05 * (std::f32::consts::TAU * 1000. * i as f32 / 48000.).sin())
        }
        fft.transform(48000, 100.);
        assert!(!fft.quiet());
        let bin = fft
            .bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!((41..=44).contains(&bin.0) && *bin.1 > 0.5);
        fft.silence(1500.);
        assert!(fft.quiet());
        assert!(fft.bands.iter().all(|v| *v < 0.01))
    }
}
