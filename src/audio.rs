//! Microphone capture with cpal (WASAPI on Windows), mixed down to mono f32 at the device rate.
//!
//! Device names come from cpal's WASAPI backend, which reads the endpoint's full
//! `PKEY_Device_FriendlyName` — so Bluetooth headsets show their complete name
//! (e.g. `Headset (AirPods Pro Hands-Free)`) instead of WinMM's 31-character truncation.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

pub struct Capture {
    stream: Option<Stream>,
    buf: Arc<Mutex<Vec<f32>>>,
    pub sample_rate: u32,
    /// True when a preferred microphone was requested but capture fell back to the system default.
    pub fell_back: bool,
}

impl Capture {
    /// Stop the stream and return (mono samples, sample rate).
    pub fn finish(mut self) -> (Vec<f32>, u32) {
        self.stream.take(); // drops the stream -> capture stops
        let samples = self.buf.lock().map(|g| g.clone()).unwrap_or_default();
        (samples, self.sample_rate)
    }
}

/// All currently connected Windows audio input devices (full friendly names, active only).
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut out: Vec<String> = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            if let Ok(n) = d.name() {
                let n = n.trim().to_string();
                if !n.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                    out.push(n);
                }
            }
        }
    }
    out
}

fn find_device(host: &cpal::Host, name: &str) -> Option<cpal::Device> {
    let want = name.trim();
    if want.is_empty() {
        return None;
    }
    let devs = host.input_devices().ok()?;
    for d in devs {
        if let Ok(n) = d.name() {
            if n.trim().eq_ignore_ascii_case(want) {
                return Some(d);
            }
        }
    }
    None
}

/// Start capture from `preferred` (a device friendly name), or the system default when `None`
/// / empty. If the saved device is unplugged or fails to open, gracefully falls back to the
/// system default input device instead of failing.
///
/// Bluetooth Hands-Free (HFP) microphones can take ~0.5–1 s to wake from standby, so a failed
/// first open is retried briefly before giving up on that device.
pub fn start_capture(preferred: Option<&str>) -> Result<Capture, String> {
    let host = cpal::default_host();
    let want = preferred.map(str::trim).filter(|s| !s.is_empty());

    if let Some(name) = want {
        if let Some(device) = find_device(&host, name) {
            match open_with_retries(&device, 3) {
                Ok(cap) => return Ok(cap),
                Err(_) => { /* fall through to the system default below */ }
            }
        }
    }

    let device = host
        .default_input_device()
        .ok_or_else(|| "No microphone found".to_string())?;
    let mut cap = open_with_retries(&device, 2)?;
    cap.fell_back = want.is_some();
    Ok(cap)
}

/// Try to open the device; on failure wait briefly (Bluetooth HFP wake-up) and retry.
fn open_with_retries(device: &cpal::Device, attempts: usize) -> Result<Capture, String> {
    let mut last = String::new();
    for i in 0..attempts.max(1) {
        match open_device(device) {
            Ok(cap) => return Ok(cap),
            Err(e) => {
                last = e;
                if i + 1 < attempts {
                    std::thread::sleep(Duration::from_millis(350));
                }
            }
        }
    }
    Err(last)
}

fn open_device(device: &cpal::Device) -> Result<Capture, String> {
    let supported = device
        .default_input_config()
        .map_err(|e| format!("microphone config: {e}"))?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let rate = config.sample_rate.0;
    let buf: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 8)));
    let err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(device, &config, buf.clone(), err.clone()),
        SampleFormat::I16 => build::<i16>(device, &config, buf.clone(), err.clone()),
        SampleFormat::U16 => build::<u16>(device, &config, buf.clone(), err.clone()),
        SampleFormat::I32 => build::<i32>(device, &config, buf.clone(), err.clone()),
        SampleFormat::F64 => build::<f64>(device, &config, buf.clone(), err.clone()),
        SampleFormat::I8 => build::<i8>(device, &config, buf.clone(), err.clone()),
        SampleFormat::U8 => build::<u8>(device, &config, buf.clone(), err.clone()),
        other => return Err(format!("unsupported sample format: {other:?}")),
    }?;

    stream
        .play()
        .map_err(|e| format!("microphone start: {e}"))?;

    if let Some(e) = err.lock().ok().and_then(|g| g.clone()) {
        return Err(format!("microphone error: {e}"));
    }
    Ok(Capture {
        stream: Some(stream),
        buf,
        sample_rate: rate,
        fell_back: false,
    })
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    buf: Arc<Mutex<Vec<f32>>>,
    err: Arc<Mutex<Option<String>>>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let stream = device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                if let Ok(mut b) = buf.try_lock() {
                    for frame in data.chunks(channels) {
                        let mut sum = 0.0f32;
                        for &s in frame {
                            let v: f32 = f32::from_sample(s);
                            sum += v;
                        }
                        b.push(sum / frame.len().max(1) as f32);
                    }
                }
            },
            move |e| {
                if let Ok(mut slot) = err.try_lock() {
                    if slot.is_none() {
                        *slot = Some(e.to_string());
                    }
                }
            },
            None,
        )
        .map_err(|e| format!("microphone stream: {e}"))?;
    Ok(stream)
}
