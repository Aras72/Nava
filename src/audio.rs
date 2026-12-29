//! Microphone capture with cpal, mixed down to mono f32 at the device sample rate.

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

pub struct Capture {
    stream: Option<Stream>,
    buf: Arc<Mutex<Vec<f32>>>,
    pub sample_rate: u32,
}

impl Capture {
    /// Stop the stream and return (mono samples, sample rate).
    pub fn finish(mut self) -> (Vec<f32>, u32) {
        self.stream.take(); // drops the stream -> capture stops
        let samples = self.buf.lock().map(|g| g.clone()).unwrap_or_default();
        (samples, self.sample_rate)
    }
}

pub fn start_capture() -> Result<Capture, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "هیچ میکروفونی پیدا نشد".to_string())?;
    let supported = device
        .default_input_config()
        .map_err(|e| format!("microphone config: {e}"))?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let rate = config.sample_rate.0;
    let buf: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 8)));
    let err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, &config, buf.clone(), err.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, buf.clone(), err.clone()),
        SampleFormat::U16 => build::<u16>(&device, &config, buf.clone(), err.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, buf.clone(), err.clone()),
        SampleFormat::F64 => build::<f64>(&device, &config, buf.clone(), err.clone()),
        SampleFormat::I8 => build::<i8>(&device, &config, buf.clone(), err.clone()),
        SampleFormat::U8 => build::<u8>(&device, &config, buf.clone(), err.clone()),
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
