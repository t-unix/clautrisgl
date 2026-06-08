//! Audio — Echtzeit-Synthese über cpal (eigener Audio-Thread, kein GIL).
//! Mischen passiert im cpal-Callback (nur Slice-Adds), die Wellenformen werden
//! in einem Scheduler-Thread vorab erzeugt — wie die Python-Variante, nur ohne
//! GIL-Stalls, daher knackfrei.

use crate::util::Rng;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const SINE: u8 = 0;
const TRI: u8 = 1;
const SQ: u8 = 2;
#[allow(dead_code)]
const SAW: u8 = 3;

const PROG: [i32; 4] = [45, 52, 48, 41]; // Am - Em - Cm-ish - F
const TRIAD: [i32; 4] = [0, 3, 7, 10];
const ARP: [i32; 4] = [0, 7, 3, 10];
const PENTA: [i32; 5] = [0, 3, 5, 7, 10];
const LOOP_STEPS: u32 = 128; // 8 Takte — langer, sich entwickelnder Loop

struct Voice {
    wave: Vec<f32>,
    start: u64,
}

struct Shared {
    play_frame: AtomicU64,
    muted: AtomicBool,
    volume: AtomicU32,    // f32-Bits
    intensity: AtomicU32, // f32-Bits
    bpm: AtomicU32,       // f32-Bits
}

fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}
fn store_f32(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Relaxed);
}

// ----------------------------- Wellenform-Generatoren -----------------------------
fn mtof(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

fn osc(kind: u8, phase: f32) -> f32 {
    match kind {
        TRI => (2.0 / PI) * phase.sin().asin(),
        SQ => phase.sin().signum() * 0.7,
        SAW => 2.0 * (phase / (2.0 * PI)).rem_euclid(1.0) - 1.0,
        _ => phase.sin(),
    }
}

fn make_tone(freq: f32, dur: f32, kind: u8, gain: f32, slide: Option<f32>, attack: f32, sr: f32) -> Vec<f32> {
    let n = (((dur + 0.02) * sr) as usize).max(1);
    let a = ((attack * sr) as usize).max(1);
    let dn = (dur * sr).max(1.0);
    let k = slide.map(|st| (st.max(1e-6) / freq).ln() / dur);
    let mut w = vec![0f32; n];
    for i in 0..n {
        let t = i as f32 / sr;
        let phase = match k {
            Some(k) => 2.0 * PI * freq * ((k * t).exp() - 1.0) / k,
            None => 2.0 * PI * freq * t,
        };
        let env = if i < a {
            (i as f32 / a as f32).powf(1.5)
        } else {
            (-3.2 * (i - a) as f32 / dn).exp()
        };
        w[i] = osc(kind, phase) * env * gain;
    }
    w
}

fn make_kick(peak: f32, sr: f32) -> Vec<f32> {
    let n = (0.24 * sr) as usize;
    let mut w = vec![0f32; n];
    let mut phase = 0f32;
    for i in 0..n {
        let t = i as f32 / sr;
        let f = 120.0 * (-t / 0.045).exp() + 45.0;
        phase += 2.0 * PI * f / sr;
        let env = (-t / 0.10).exp();
        w[i] = phase.sin() * env * peak;
    }
    w
}

fn make_hat(g: f32, len: f32, sr: f32, rng: &mut Rng) -> Vec<f32> {
    let n = ((len * sr) as usize).max(1);
    let mut w = vec![0f32; n];
    let mut prev = 0f32;
    for i in 0..n {
        let raw = rng.sym();
        let hp = raw - prev; // grober Highpass
        prev = raw;
        let env = (1.0 - i as f32 / n as f32).powf(1.2);
        w[i] = hp * env * g;
    }
    w
}

fn make_riser(dur: f32, gain: f32, sr: f32, rng: &mut Rng) -> Vec<f32> {
    let n = ((dur * sr) as usize).max(1);
    let mut w = vec![0f32; n];
    let mut prev = 0f32;
    for i in 0..n {
        let raw = rng.sym();
        let hp = raw - prev;
        prev = raw;
        let t = i as f32 / n as f32;
        w[i] = hp * (t * t) * (0.3 + 0.7 * t) * gain;
    }
    w
}

// ----------------------------- Sequencer -----------------------------
fn gen_step(step: u32, start: u64, sr: f32, bpm: f32, intens: f32, tx: &Sender<Voice>) {
    let sd = 60.0 / bpm / 4.0;
    let bar = (step / 16) % 8;
    let root = PROG[(bar % 4) as usize] as f32;
    let beat = step % 16;
    let phrase = bar / 4;
    let mut rng = Rng::seeded(step as u64 * 9173 + bar as u64 * 31);
    let slow = 0.5 + 0.5 * ((step as f32 / LOOP_STEPS as f32) * 2.0 * PI).sin();
    let send = |w: Vec<f32>, when: f32| {
        let _ = tx.send(Voice {
            wave: w,
            start: start + (when * sr) as u64,
        });
    };

    // Kick — ruhiger Puls, in Phrase B / bei Aktion verdichtet
    if beat == 0 || beat == 8 {
        send(make_kick(0.30, sr), 0.0);
    }
    if (phrase == 1 || intens > 0.4) && beat == 12 {
        send(make_kick(0.24, sr), 0.0);
    }
    // Hi-Hats
    if beat % 4 == 2 {
        send(make_hat(0.035, 0.025, sr, &mut rng), 0.0);
    }
    if (phrase == 1 || intens > 0.3) && beat % 2 == 1 {
        send(make_hat(0.020 + 0.02 * intens, 0.025, sr, &mut rng), 0.0);
    }
    if bar % 2 == 1 && beat == 14 {
        send(make_hat(0.05, 0.09, sr, &mut rng), 0.0); // offene Hat
    }
    // Sub-Bass + weiches Pad
    if beat == 0 {
        send(make_tone(mtof(root - 12.0), sd * 14.0, SINE, 0.11, None, 0.02, sr), 0.0);
        for iv in TRIAD {
            send(make_tone(mtof(root + iv as f32), sd * 15.0, SINE, 0.026 + 0.01 * slow, None, 0.6, sr), 0.0);
        }
    }
    // Lead-Arpeggio (Oktave je Phrase)
    if beat % 4 == 0 {
        let oct = if phrase == 0 { 12.0 } else { 19.0 };
        let note = root + oct + ARP[((step / 4) % 4) as usize] as f32;
        let kind = if bar % 4 != 3 { TRI } else { SQ };
        send(make_tone(mtof(note), sd * 3.0, kind, 0.045, None, 0.05, sr), 0.0);
    }
    // Melodische Fills
    if (phrase == 1 || intens > 0.5) && (beat == 6 || beat == 10 || beat == 14) {
        let m = root + 24.0 + PENTA[rng.below(PENTA.len())] as f32;
        send(make_tone(mtof(m), sd * 2.5, TRI, 0.05, None, 0.01, sr), 0.0);
    }
    // gelegentlicher Geisternoten-Shaker
    if intens > 0.2 && rng.next_f32() < 0.10 + 0.2 * intens {
        send(make_hat(0.015, 0.025, sr, &mut rng), sd * 0.5);
    }
}

// ----------------------------- Stream -----------------------------
fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    shared: Arc<Shared>,
    rx: Receiver<Voice>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32>,
{
    let mut voices: Vec<Voice> = Vec::with_capacity(256);
    let mut mono: Vec<f32> = Vec::new();
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            while let Ok(v) = rx.try_recv() {
                voices.push(v);
            }
            let frames = data.len() / channels.max(1);
            mono.clear();
            mono.resize(frames, 0.0);
            let pf = shared.play_frame.load(Relaxed);
            voices.retain(|v| {
                let i0 = pf as i64 - v.start as i64;
                let len = v.wave.len() as i64;
                if i0 + frames as i64 <= 0 {
                    return true; // liegt noch in der Zukunft
                }
                if i0 >= len {
                    return false; // fertig
                }
                let o0 = if i0 < 0 { (-i0) as usize } else { 0 };
                let s0 = if i0 > 0 { i0 as usize } else { 0 };
                let n = (frames - o0).min(v.wave.len() - s0);
                for k in 0..n {
                    mono[o0 + k] += v.wave[s0 + k];
                }
                (s0 + n) < v.wave.len()
            });
            // Intensität klingt langsam ab
            let inten = load_f32(&shared.intensity);
            store_f32(&shared.intensity, inten * 0.999f32.powi(frames as i32));
            let vol = if shared.muted.load(Relaxed) { 0.0 } else { load_f32(&shared.volume) };
            for i in 0..frames {
                let s = (mono[i] * vol).clamp(-1.0, 1.0);
                let t = T::from_sample(s);
                for c in 0..channels {
                    data[i * channels + c] = t;
                }
            }
            shared.play_frame.store(pf + frames as u64, Relaxed);
        },
        |_err| {},
        None,
    )
}

pub struct Synth {
    shared: Arc<Shared>,
    tx: Sender<Voice>,
    sr: f32,
    enabled: bool,
    stop: Arc<AtomicBool>,
    sched: Option<JoinHandle<()>>,
    _stream: cpal::Stream,
}

impl Synth {
    pub fn new() -> Option<Synth> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let supported = device.default_output_config().ok()?;
        let sr = supported.sample_rate().0 as f32;
        let channels = supported.channels() as usize;
        let fmt = supported.sample_format();
        let config: cpal::StreamConfig = supported.config();

        let shared = Arc::new(Shared {
            play_frame: AtomicU64::new(0),
            muted: AtomicBool::new(false),
            volume: AtomicU32::new(0.45f32.to_bits()),
            intensity: AtomicU32::new(0.0f32.to_bits()),
            bpm: AtomicU32::new(92.0f32.to_bits()),
        });
        let (tx, rx) = channel::<Voice>();

        let stream = match fmt {
            SampleFormat::F32 => build_stream::<f32>(&device, &config, channels, shared.clone(), rx),
            SampleFormat::I16 => build_stream::<i16>(&device, &config, channels, shared.clone(), rx),
            SampleFormat::U16 => build_stream::<u16>(&device, &config, channels, shared.clone(), rx),
            _ => return None,
        }
        .ok()?;
        stream.play().ok()?;

        // Scheduler-Thread: erzeugt Wellenformen 250 ms voraus
        let stop = Arc::new(AtomicBool::new(false));
        let sh = shared.clone();
        let tx2 = tx.clone();
        let stop2 = stop.clone();
        let sched = thread::spawn(move || {
            let mut step: u32 = 0;
            let mut next_note: u64 = (0.05 * sr) as u64;
            while !stop2.load(Relaxed) {
                let bpm = load_f32(&sh.bpm);
                let sd_frames = (((60.0 / bpm / 4.0) * sr) as u64).max(1);
                let pf = sh.play_frame.load(Relaxed);
                let intens = load_f32(&sh.intensity);
                let horizon = pf + (0.25 * sr) as u64;
                while next_note < horizon {
                    gen_step(step, next_note, sr, bpm, intens, &tx2);
                    step = (step + 1) % LOOP_STEPS;
                    next_note += sd_frames;
                }
                thread::sleep(Duration::from_millis(12));
            }
        });

        Some(Synth {
            shared,
            tx,
            sr,
            enabled: true,
            stop,
            sched: Some(sched),
            _stream: stream,
        })
    }

    fn enqueue(&self, wave: Vec<f32>, delay: f32) {
        if !self.enabled {
            return;
        }
        let start = self.shared.play_frame.load(Relaxed) + (delay * self.sr) as u64;
        let _ = self.tx.send(Voice { wave, start });
    }

    // ----- Steuerung -----
    pub fn set_level(&self, lvl: u64) {
        store_f32(&self.shared.bpm, (92.0 + (lvl as f32 - 1.0) * 9.0).min(170.0));
    }
    pub fn toggle_mute(&self) -> bool {
        let m = !self.shared.muted.load(Relaxed);
        self.shared.muted.store(m, Relaxed);
        m
    }
    pub fn add_volume(&self, d: f32) -> f32 {
        let v = (load_f32(&self.shared.volume) + d).clamp(0.0, 1.0);
        store_f32(&self.shared.volume, v);
        v
    }
    pub fn bump(&self, amt: f32) {
        store_f32(&self.shared.intensity, (load_f32(&self.shared.intensity) + amt).min(1.0));
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn muted(&self) -> bool {
        self.shared.muted.load(Relaxed)
    }
    pub fn volume(&self) -> f32 {
        load_f32(&self.shared.volume)
    }

    // ----- SFX -----
    pub fn sfx_move(&self) {
        self.enqueue(make_tone(294.0, 0.05, SINE, 0.05, None, 0.01, self.sr), 0.0);
    }
    pub fn sfx_rotate(&self) {
        self.enqueue(make_tone(440.0, 0.06, TRI, 0.06, None, 0.01, self.sr), 0.0);
    }
    pub fn sfx_soft(&self) {
        self.enqueue(make_tone(196.0, 0.04, SINE, 0.04, None, 0.01, self.sr), 0.0);
    }
    pub fn sfx_lock(&self) {
        self.enqueue(make_tone(110.0, 0.12, SINE, 0.10, Some(70.0), 0.01, self.sr), 0.0);
    }
    pub fn sfx_hard(&self) {
        self.enqueue(make_tone(82.0, 0.16, TRI, 0.14, Some(48.0), 0.01, self.sr), 0.0);
        self.enqueue(make_tone(60.0, 0.10, SINE, 0.10, Some(40.0), 0.01, self.sr), 0.0);
    }
    pub fn sfx_clear(&self, n: u32) {
        self.bump(0.5 + 0.18 * n as f32);
        let sr = self.sr;
        let mut rng = Rng::seeded(self.shared.play_frame.load(Relaxed) ^ 0xABCD);
        let steps = 4 + n * 2;
        for i in 0..steps {
            let m = 67.0 + i as f32 * 3.0;
            let d = i as f32 * 0.045;
            self.enqueue(make_tone(mtof(m), 0.28, TRI, 0.085, None, 0.005, sr), d);
            self.enqueue(make_tone(mtof(m + 12.0), 0.20, SINE, 0.04, None, 0.005, sr), d);
        }
        self.enqueue(make_riser(0.18 + 0.07 * n as f32, 0.07 + 0.02 * n as f32, sr, &mut rng), 0.0);
        if n >= 4 {
            for (k, iv) in [0, 4, 7, 12, 16, 19].iter().enumerate() {
                self.enqueue(make_tone(mtof(60.0 + *iv as f32), 0.9, TRI, 0.08, None, 0.01, sr), 0.18 + k as f32 * 0.02);
            }
            self.enqueue(make_tone(mtof(36.0), 0.9, SINE, 0.12, None, 0.02, sr), 0.18);
        }
    }
    pub fn sfx_levelup(&self) {
        self.bump(0.6);
        let sr = self.sr;
        for (i, m) in [60, 64, 67, 72, 76, 79].iter().enumerate() {
            self.enqueue(make_tone(mtof(*m as f32), 0.20, SINE, 0.10, None, 0.01, sr), i as f32 * 0.07);
        }
        let mut rng = Rng::seeded(self.shared.play_frame.load(Relaxed) ^ 0x77);
        self.enqueue(make_riser(0.4, 0.06, sr, &mut rng), 0.0);
    }
    pub fn sfx_over(&self) {
        self.enqueue(make_tone(220.0, 0.7, SINE, 0.14, Some(55.0), 0.01, self.sr), 0.0);
        self.enqueue(make_tone(110.0, 0.9, TRI, 0.08, Some(40.0), 0.02, self.sr), 0.0);
    }
}

impl Drop for Synth {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(h) = self.sched.take() {
            let _ = h.join();
        }
    }
}
