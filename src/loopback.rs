//! Live system-audio capture through Windows WASAPI loopback (cpal), downmixed to mono
//! and split into speech chunks by a lightweight energy VAD, ready for transcription.
//!
//! cpal's WASAPI host transparently enables loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) when
//! an output device ("speakers") is opened as an input stream, so this captures exactly what
//! is playing on the system — no microphone and no virtual audio cable needed.
//!
//! Only called when the user explicitly turns Live Subtitles on; dropping [`LiveCapture`]
//! stops the WASAPI stream immediately and joins the chunker thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

/// Sample rate the ASR models expect (mono f32).
pub const TARGET_RATE: u32 = 16_000;

/// Frame the energy VAD works on (ms).
const FRAME_MS: u32 = 20;
/// Flush a chunk after this much silence, once enough speech was heard.
const SILENCE_FLUSH_MS: u32 = 240;
/// Never let a chunk grow past this: continuous speech still produces rolling subtitles.
const MAX_CHUNK_MS: u32 = 1_200;
/// Bursts shorter than this are treated as noise and dropped.
const MIN_SPEECH_MS: u32 = 450;
/// Frames of audio kept before speech onset so the first word is not clipped (13 × 20 ms).
const PRE_ROLL_FRAMES: usize = 13;
/// Frames kept after a max-length cut as the start of the next chunk (8 × 20 ms).
const TAIL_FRAMES: usize = 8;
/// Silence frames kept at the end of a flushed chunk (10 × 20 ms = 200 ms breath).
const END_SILENCE_FRAMES: u32 = 10;

pub enum LiveEvent {
    /// A speech chunk, 16 kHz mono f32, ready to transcribe.
    Chunk(Vec<f32>),
    /// The stream failed (device removed / format change): the owner may reopen it.
    Stopped,
}

// ---------------------------------------------------------------------------
// Energy VAD chunker (pure — no OS audio dependency, covered by --selftest)
// ---------------------------------------------------------------------------

pub struct Chunker {
    rate: u32,
    frame: usize,
    pending: Vec<f32>,
    pre_roll: Vec<f32>,
    chunk: Vec<f32>,
    in_speech: bool,
    speech_frames: u32,
    silence_frames: u32,
    voiced_run_frames: u32,
    noise: f32,
}

impl Chunker {
    pub fn new(rate: u32) -> Self {
        let rate = rate.clamp(8_000, 384_000);
        let frame = ((rate as f32 * FRAME_MS as f32) / 1000.0).round().max(1.0) as usize;
        Self {
            rate,
            frame,
            pending: Vec::new(),
            pre_roll: Vec::new(),
            chunk: Vec::new(),
            in_speech: false,
            speech_frames: 0,
            silence_frames: 0,
            voiced_run_frames: 0,
            noise: 0.002,
        }
    }

    #[inline]
    fn threshold(&self) -> f32 {
        (self.noise * 3.0).clamp(0.0025, 0.03)
    }

    fn reset(&mut self, tail: Vec<f32>) {
        self.in_speech = false;
        self.speech_frames = 0;
        self.silence_frames = 0;
        self.voiced_run_frames = 0;
        self.chunk.clear();
        self.pre_roll.clear();
        let max = PRE_ROLL_FRAMES * self.frame;
        let from = tail.len().saturating_sub(max);
        self.pre_roll.extend_from_slice(&tail[from..]);
    }

    fn to_16k(&self, samples: &[f32]) -> Vec<f32> {
        if self.rate == TARGET_RATE {
            samples.to_vec()
        } else {
            tinyasr::lid::resample(samples, self.rate, TARGET_RATE)
        }
    }

    /// Feed mono samples at the device rate; returns any completed 16 kHz speech chunks.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        let mut out = Vec::new();
        if samples.is_empty() {
            return out;
        }
        self.pending.extend_from_slice(samples);
        let frames = self.pending.len() / self.frame;
        if frames == 0 {
            return out;
        }
        let work: Vec<f32> = self.pending.drain(..frames * self.frame).collect();
        for frame in work.chunks_exact(self.frame) {
            let rms = (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
            let speech = rms.is_finite() && rms > self.threshold();

            if !self.in_speech {
                self.pre_roll.extend_from_slice(frame);
                let max = (PRE_ROLL_FRAMES + 1) * self.frame;
                if self.pre_roll.len() > max {
                    let cut = self.pre_roll.len() - max;
                    self.pre_roll.drain(..cut);
                }
                if speech {
                    self.voiced_run_frames += 1;
                    // Two voiced frames in a row start a chunk (a single spike is ignored).
                    if self.voiced_run_frames >= 2 {
                        self.in_speech = true;
                        self.chunk.clear();
                        self.chunk.extend_from_slice(&self.pre_roll);
                        self.speech_frames = 2;
                        self.silence_frames = 0;
                        self.pre_roll.clear();
                    }
                } else {
                    self.voiced_run_frames = 0;
                    self.noise = (self.noise * 0.97 + rms * 0.03).clamp(0.0, 0.02);
                }
                continue;
            }

            self.chunk.extend_from_slice(frame);
            if speech {
                self.speech_frames += 1;
                self.silence_frames = 0;
            } else {
                self.silence_frames += 1;
            }

            let silence_ms = self.silence_frames * FRAME_MS;
            let chunk_ms = (self.chunk.len() / self.frame) as u32 * FRAME_MS;

            if silence_ms >= SILENCE_FLUSH_MS {
                if self.speech_frames * FRAME_MS >= MIN_SPEECH_MS {
                    // Trim the trailing silence down to a short breath.
                    let drop_frames = self.silence_frames.saturating_sub(END_SILENCE_FRAMES) as usize;
                    let keep_len = self
                        .chunk
                        .len()
                        .saturating_sub(drop_frames * self.frame);
                    let tail: Vec<f32> = self.chunk[keep_len..].to_vec();
                    let pcm16 = self.to_16k(&self.chunk[..keep_len]);
                    if !pcm16.is_empty() {
                        out.push(pcm16);
                    }
                    self.reset(tail);
                } else {
                    // Too short to be speech: a blip. Drop it, keep the tail as pre-roll.
                    let n = self.chunk.len();
                    let tail: Vec<f32> = self.chunk[n.saturating_sub(TAIL_FRAMES * self.frame)..].to_vec();
                    self.reset(tail);
                }
            } else if chunk_ms >= MAX_CHUNK_MS {
                // Continuous speech: flush a rolling chunk and keep a small overlap.
                let n = self.chunk.len();
                let tail: Vec<f32> = self.chunk[n.saturating_sub(TAIL_FRAMES * self.frame)..].to_vec();
                let pcm16 = self.to_16k(&self.chunk);
                if !pcm16.is_empty() {
                    out.push(pcm16);
                }
                self.reset(tail);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// WASAPI loopback capture
// ---------------------------------------------------------------------------

pub struct LiveCapture {
    stream: Option<Stream>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl LiveCapture {
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Dropping the cpal stream releases the WASAPI client and stops capture immediately.
        self.stream.take();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }

    /// Stop the loopback stream and join the chunker thread.
    pub fn stop(mut self) {
        self.shutdown();
    }
}

impl Drop for LiveCapture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Open the default output device in WASAPI loopback mode and start sending speech chunks
/// through `tx`. Returns an error string when there is no output device or the stream
/// cannot be opened — never panics.
pub fn start(tx: Sender<LiveEvent>) -> Result<LiveCapture, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("output config: {e}"))?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.config();
    let rate = config.sample_rate.0.max(1);
    let shared: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize / 4)));
    let err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));

    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, &config, rate, shared.clone(), err.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, rate, shared.clone(), err.clone()),
        SampleFormat::U16 => build::<u16>(&device, &config, rate, shared.clone(), err.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, rate, shared.clone(), err.clone()),
        SampleFormat::F64 => build::<f64>(&device, &config, rate, shared.clone(), err.clone()),
        SampleFormat::I8 => build::<i8>(&device, &config, rate, shared.clone(), err.clone()),
        SampleFormat::U8 => build::<u8>(&device, &config, rate, shared.clone(), err.clone()),
        other => Err(format!("unsupported sample format: {other:?}")),
    }?;

    stream.play().map_err(|e| format!("audio start: {e}"))?;
    if let Some(e) = err.lock().ok().and_then(|g| g.clone()) {
        return Err(format!("audio stream: {e}"));
    }

    let join = {
        let stop = stop.clone();
        let tx = tx.clone();
        std::thread::spawn(move || chunker_thread(rate, shared, err, stop, tx))
    };
    Ok(LiveCapture {
        stream: Some(stream),
        stop,
        join: Some(join),
    })
}

fn chunker_thread(
    rate: u32,
    shared: Arc<Mutex<Vec<f32>>>,
    err: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    tx: Sender<LiveEvent>,
) {
    let mut chunker = Chunker::new(rate);
    let mut batch: Vec<f32> = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        batch.clear();
        if let Ok(mut g) = shared.lock() {
            std::mem::swap(&mut *g, &mut batch);
        }
        if !batch.is_empty() {
            for c in chunker.push(&batch) {
                if tx.send(LiveEvent::Chunk(c)).is_err() {
                    return;
                }
            }
        }
        let failed = err
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .is_some();
        if failed {
            let _ = tx.send(LiveEvent::Stopped);
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    sample_rate: u32,
    shared: Arc<Mutex<Vec<f32>>>,
    err: Arc<Mutex<Option<String>>>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    // An output device opened as an input stream is WASAPI loopback capture in cpal.
    let stream = device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                if let Ok(mut b) = shared.try_lock() {
                    // Keep the backlog bounded (a few seconds at most) if the consumer lags.
                    let cap = (sample_rate as usize) * 30;
                    if b.len() < cap {
                        for frame in data.chunks(channels) {
                            let mut sum = 0.0f32;
                            for &s in frame {
                                let v: f32 = f32::from_sample(s);
                                sum += v;
                            }
                            b.push(sum / frame.len().max(1) as f32);
                        }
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
        .map_err(|e| format!("loopback stream: {e}"))?;
    Ok(stream)
}

/// Offline self-test of the loopback VAD chunker (no audio device needed): silence
/// produces nothing, a short blip is dropped, real-length speech flushes one 16 kHz chunk
/// and continuous audio flushes a rolling chunk at the maximum length.
pub fn chunker_selftest() -> Result<String, String> {
    let rate = 48_000u32;
    let tone = |secs: f32, amp: f32, hz: f32| -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n)
            .map(|i| (i as f32 * std::f32::consts::TAU * hz / rate as f32).sin() * amp)
            .collect()
    };

    // 1) Pure silence -> no chunk.
    let mut ch = Chunker::new(rate);
    let mut silence_chunks = 0usize;
    for _ in 0..80 {
        silence_chunks += ch.push(&tone(0.025, 0.0, 0.0)).len();
    }
    if silence_chunks != 0 {
        return Err(format!("silence produced {silence_chunks} chunk(s)"));
    }

    // 2) Short blip (0.3 s) + silence -> dropped.
    let mut ch = Chunker::new(rate);
    let mut blip_chunks = 0usize;
    for _ in 0..12 {
        blip_chunks += ch.push(&tone(0.025, 0.08, 220.0)).len();
    }
    for _ in 0..40 {
        blip_chunks += ch.push(&tone(0.025, 0.0, 0.0)).len();
    }
    if blip_chunks != 0 {
        return Err(format!("short blip produced {blip_chunks} chunk(s)"));
    }

    // 3) 1.0 s speech-like tone + 0.8 s silence -> one ~16 kHz chunk, flushed after the
    //    short ~240 ms breath pause (below the 1.2 s rolling cap).
    let mut ch = Chunker::new(rate);
    let mut got: Vec<Vec<f32>> = Vec::new();
    for _ in 0..40 {
        got.extend(ch.push(&tone(0.025, 0.08, 220.0)));
    }
    // Only 0.3 s of silence (a little over the 240 ms flush delay): the chunk must be out.
    let mut early = 0usize;
    for _ in 0..12 {
        let chunk = ch.push(&tone(0.025, 0.0, 0.0));
        early += chunk.len();
        got.extend(chunk);
    }
    if early != 1 || got.len() != 1 {
        return Err(format!(
            "expected 1 chunk flushed within 300 ms of silence, got {early} early / {}",
            got.len()
        ));
    }
    for _ in 0..16 {
        got.extend(ch.push(&tone(0.025, 0.0, 0.0)));
    }
    if got.len() != 1 {
        return Err(format!("expected 1 chunk for one utterance, got {}", got.len()));
    }
    let c = &got[0];
    let dur = c.len() as f32 / TARGET_RATE as f32;
    if !(0.9..=1.3).contains(&dur) {
        return Err(format!("unexpected single-chunk duration {dur:.2}s"));
    }
    if c.iter().any(|s| !s.is_finite()) {
        return Err("chunk contains non-finite samples".into());
    }

    // 4) Continuous 6 s tone -> rolling chunk flush at the max length (~1.20 s).
    let mut ch = Chunker::new(rate);
    let mut rolling: Vec<Vec<f32>> = Vec::new();
    for _ in 0..240 {
        rolling.extend(ch.push(&tone(0.025, 0.08, 220.0)));
    }
    if rolling.len() < 4 {
        return Err(format!(
            "continuous speech produced {} rolling chunk(s); expected >= 4 within 6 s at 1.20 s chunks",
            rolling.len()
        ));
    }
    let first = rolling[0].len() as f32 / TARGET_RATE as f32;
    if !(1.1..=1.3).contains(&first) {
        return Err(format!("rolling chunk flushed at {first:.2}s instead of ~1.20s"));
    }

    // 5) A quick phrase (0.6 s) is now long enough to be kept (min speech ~0.45 s).
    let mut ch = Chunker::new(rate);
    let mut quick: Vec<Vec<f32>> = Vec::new();
    for _ in 0..24 {
        quick.extend(ch.push(&tone(0.025, 0.08, 220.0)));
    }
    for _ in 0..24 {
        quick.extend(ch.push(&tone(0.025, 0.0, 0.0)));
    }
    if quick.len() != 1 {
        return Err(format!(
            "expected 1 chunk for a 0.6 s phrase, got {}",
            quick.len()
        ));
    }

    // 6) A very short 0.3 s blip with speech-level volume is still dropped (min speech ~0.45 s).
    let mut ch = Chunker::new(rate);
    let mut tiny: Vec<Vec<f32>> = Vec::new();
    for _ in 0..12 {
        tiny.extend(ch.push(&tone(0.025, 0.08, 220.0)));
    }
    for _ in 0..24 {
        tiny.extend(ch.push(&tone(0.025, 0.0, 0.0)));
    }
    if !tiny.is_empty() {
        return Err(format!(
            "expected 0 chunks for a 0.3 s blip, got {}",
            tiny.len()
        ));
    }

    Ok(format!(
        "chunker_ok single_dur={dur:.2}s single_samples={} rolling_chunks={} rolling_first={first:.2}s quick_chunks={} quick_dur={:.2}s\n",
        c.len(),
        rolling.len(),
        quick.len(),
        quick[0].len() as f32 / TARGET_RATE as f32
    ))
}
