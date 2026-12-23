//! Copies a voice from a short recording. The natural voices say the words, in any language they know, and
//! the sound stage of Chatterbox Turbo (Resemble AI, MIT) then gives them the copied voice.
use crate::download::{File, Progress, fetch_all};
use anyhow::{Context, Result, anyhow, ensure};
use ort::session::Session;
use ort::value::Tensor;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const FILES: [File; 4] = [
    File {
        id: "voice copier",
        file: "speech_encoder_q4.onnx",
        url: "https://huggingface.co/Masterx/chatterbox-nano-ONNX/resolve/dd54e272a5706eebebcd781d69cfb47463441218/onnx/speech_encoder_q4.onnx",
        sha: "6baedcdbab54c07bcad345a343b8dceecfeb5893c955096ceb7e2024513ea283",
        mb: 1,
    },
    File {
        id: "voice copier",
        file: "speech_encoder_q4.onnx_data",
        url: "https://huggingface.co/Masterx/chatterbox-nano-ONNX/resolve/dd54e272a5706eebebcd781d69cfb47463441218/onnx/speech_encoder_q4.onnx_data",
        sha: "15f4e52b0bd202275c5d70e922b8f9eeb9fec3ce1f7a3410144e68c45b6a2900",
        mb: 131,
    },
    File {
        id: "voice copier",
        file: "conditional_decoder_q4.onnx",
        url: "https://huggingface.co/ResembleAI/chatterbox-turbo-ONNX/resolve/d21799bd0354adb85e348b8a0442a8405110a2cf/onnx/conditional_decoder_q4.onnx",
        sha: "dccb7a6cea3472dc7f7d070eeb70ade18e6327fb4ec61a3d62cf211bfed90ea2",
        mb: 2,
    },
    File {
        id: "voice copier",
        file: "conditional_decoder_q4.onnx_data",
        url: "https://huggingface.co/ResembleAI/chatterbox-turbo-ONNX/resolve/d21799bd0354adb85e348b8a0442a8405110a2cf/onnx/conditional_decoder_q4.onnx_data",
        sha: "b5c5317e0b79a1a19dd3d5e2b2091ea06b15716716ab801a54eaeb906c6971ec",
        mb: 246,
    },
];
/// Everything here runs at this rate.
pub const RATE: usize = 24000;
/// The part of the recording that is imitated directly; more is slower without sounding closer.
const EXAMPLE: usize = 6 * RATE;
/// The encoder reads at most ten seconds at a time.
const PIECE: usize = 19 * RATE / 2;
const SPEAKER: usize = 192;
const MELS: usize = 80;
/// The sound code for silence, which lets the last word finish.
const SILENCE: i64 = 4299;
/// The built-in voices that gave the closest copies in tests, and the pitch in Hz that separates them.
const BASES: (i32, i32, f32) = (3, 8, 155.0);

struct Engine {
    encoder: Session,
    decoder: Session,
}
/// What is kept of a recording.
struct Print {
    tokens: Vec<i64>,
    speaker: Vec<f32>,
    features: Vec<f32>,
}

pub struct Clones {
    dir: PathBuf,
    http: reqwest::Client,
    pub progress: Progress,
    engine: Arc<Mutex<Option<Engine>>>,
}
impl Clones {
    pub fn new(dir: PathBuf, http: reqwest::Client) -> Self {
        Self { dir, http, progress: Progress::default(), engine: Default::default() }
    }
    pub fn installed(&self) -> bool {
        FILES.iter().all(|f| self.dir.join(f.file).is_file())
    }
    pub fn status(&self) -> Value {
        let (progress, error) = self.progress.get();
        json!({ "installed": self.installed(), "mb": FILES.iter().map(|f| f.mb).sum::<u32>(), "progress": progress, "error": error })
    }
    pub async fn install(&self) {
        let r = fetch_all(&FILES, &self.http, &self.dir, &self.progress).await;
        self.progress.end(r);
        self.warm();
    }
    /// Loads the models before the first sentence needs them.
    pub fn warm(&self) {
        if self.installed() {
            let (dir, engine) = (self.dir.clone(), self.engine.clone());
            tokio::task::spawn_blocking(move || {
                // The first run is several times slower than the rest, so it happens here, on a second of a low hum.
                let ready = engine.try_lock().map_or(true, |e| e.is_some());
                let hum: Vec<f32> = (0..RATE).map(|i| (i as f32 * 0.03).sin() * 0.1).collect();
                let run = |e: &mut Engine| e.listen(&hum).and_then(|p| e.speak(&p, &p.tokens));
                if let Err(e) = if ready { Ok(vec![]) } else { with(&engine, &dir, run) } {
                    tracing::warn!("{e:#}");
                }
            });
        }
    }
    /// Turns a recording into a print, and picks the built-in voice to speak underneath.
    pub async fn study(&self, mut sound: Vec<f32>) -> Result<(Vec<u8>, i32)> {
        ensure!(self.installed(), "Voice copying isn't installed yet.");
        ensure!(sound.len() >= 4 * RATE, "That recording is too short. Use at least five seconds of speech.");
        ensure!(sound.iter().all(|x| x.is_finite()), "That recording is damaged.");
        sound.truncate(10 * RATE);
        let hz = pitch(&sound).context("No clear voice was found in that recording.")?;
        let (high, low, limit) = BASES;
        let base = if hz > limit { high } else { low };
        let (dir, engine) = (self.dir.clone(), self.engine.clone());
        let print = tokio::task::spawn_blocking(move || {
            with(&engine, &dir, |e| {
                let speaker = e.listen(&sound)?.speaker;
                Ok(Print { speaker, ..e.listen(&sound[..sound.len().min(EXAMPLE)])? })
            })
        })
        .await??;
        Ok((print.save(), base))
    }
    /// Says the same thing again in the voice of `print`.
    pub async fn wear(&self, print: PathBuf, sound: Vec<f32>, rate: u32) -> Result<(Vec<f32>, u32)> {
        let print = Print::load(&tokio::fs::read(print).await.context("The copied voice is gone. Add the recording again.")?)?;
        let (dir, engine) = (self.dir.clone(), self.engine.clone());
        tokio::task::spawn_blocking(move || {
            let sound = resample(&sound, rate as usize, RATE);
            with(&engine, &dir, |e| {
                let mut out = Vec::with_capacity(sound.len());
                for piece in pieces(&sound) {
                    let tokens = e.listen(piece)?.tokens;
                    let mut said = e.speak(&print, &tokens)?;
                    // Keep the loudness of the original.
                    let gain = (loudness(piece) / loudness(&said).max(1e-4)).min(4.0);
                    said.iter_mut().for_each(|x| *x *= gain);
                    out.extend(said);
                }
                Ok((out, RATE as u32))
            })
        })
        .await?
    }
}

/// Runs `f` on the engine, loading it first if necessary.
fn with<T>(engine: &Mutex<Option<Engine>>, dir: &Path, f: impl FnOnce(&mut Engine) -> Result<T>) -> Result<T> {
    let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
    if e.is_none() {
        *e = Some(Engine { encoder: open(&dir.join(FILES[0].file))?, decoder: open(&dir.join(FILES[2].file))? });
    }
    f(e.as_mut().unwrap())
}

unsafe extern "C" {
    /// Part of the ONNX Runtime inside sherpa-onnx.
    fn OrtGetApiBase() -> *const ort::sys::OrtApiBase;
}
fn runtime() -> Result<&'static ort::environment::Environment> {
    static ENV: OnceLock<std::result::Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        // SAFETY: the function comes from the statically linked runtime, and its table lives as long as the program.
        unsafe {
            let api = ((*OrtGetApiBase()).GetApi)(ort::sys::ORT_API_VERSION);
            if api.is_null() {
                return Err("the built-in runtime is too old".into());
            }
            ort::set_api(std::ptr::read(api));
        }
        ort::init().with_name("aifamily").with_telemetry(false).build().map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| anyhow!("Voice copying could not start: {e}"))
}
fn open(file: &Path) -> Result<Session> {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    let e = |e: String| anyhow!("Voice copying could not start: {e}");
    let mut b = Session::builder(runtime()?).map_err(|x| e(x.to_string()))?.with_intra_threads(threads).map_err(|x| e(x.to_string()))?;
    b.commit_from_file(file).map_err(|x| e(x.to_string()))
}

impl Engine {
    fn listen(&mut self, sound: &[f32]) -> Result<Print> {
        let out = self.encoder.run(ort::inputs!["audio_values" => Tensor::from_array(([1, sound.len()], sound.to_vec()))?])?;
        Ok(Print {
            tokens: out["audio_tokens"].try_extract_tensor::<i64>()?.1.to_vec(),
            speaker: out["speaker_embeddings"].try_extract_tensor::<f32>()?.1.to_vec(),
            features: out["speaker_features"].try_extract_tensor::<f32>()?.1.to_vec(),
        })
    }
    fn speak(&mut self, p: &Print, tokens: &[i64]) -> Result<Vec<f32>> {
        let all: Vec<i64> = p.tokens.iter().chain(tokens).copied().chain([SILENCE; 3]).collect();
        let out = self.decoder.run(ort::inputs![
            "speech_tokens" => Tensor::from_array(([1, all.len()], all))?,
            "speaker_embeddings" => Tensor::from_array(([1, SPEAKER], p.speaker.clone()))?,
            "speaker_features" => Tensor::from_array(([1, p.features.len() / MELS, MELS], p.features.clone()))?,
        ])?;
        Ok(out["waveform"].try_extract_tensor::<f32>()?.1.to_vec())
    }
}

const MAGIC: &[u8; 4] = b"AFV1";
impl Print {
    fn save(&self) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        b.extend((self.tokens.len() as u32).to_le_bytes());
        b.extend(self.tokens.iter().flat_map(|t| (*t as u32).to_le_bytes()));
        b.extend(self.speaker.iter().chain(&self.features).flat_map(|x| x.to_le_bytes()));
        b
    }
    fn load(b: &[u8]) -> Result<Self> {
        let read = || {
            let (head, rest) = b.strip_prefix(MAGIC)?.split_first_chunk::<4>()?;
            let n = u32::from_le_bytes(*head) as usize;
            let (tokens, floats) = rest.split_at_checked(n.checked_mul(4)?)?;
            let word = |c: &[u8]| [c[0], c[1], c[2], c[3]];
            let mut speaker: Vec<f32> = floats.chunks_exact(4).map(|c| f32::from_le_bytes(word(c))).collect();
            let ok = floats.len() % 4 == 0 && speaker.len() > SPEAKER && (speaker.len() - SPEAKER) % MELS == 0;
            let features = ok.then(|| speaker.split_off(SPEAKER))?;
            Some(Self { tokens: tokens.chunks_exact(4).map(|c| u32::from_le_bytes(word(c)) as i64).collect(), speaker, features })
        };
        read().context("The copied voice is damaged. Add the recording again.")
    }
}

fn loudness(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Cuts long speech at its quietest moments.
fn pieces(mut x: &[f32]) -> Vec<&[f32]> {
    let (mut out, win) = (vec![], RATE / 25);
    while x.len() > PIECE {
        let from = PIECE * 6 / 10;
        let cut = (from..PIECE - win).step_by(win / 2).min_by(|a, b| loudness(&x[*a..a + win]).total_cmp(&loudness(&x[*b..b + win]))).unwrap_or(from) + win / 2;
        let (a, b) = x.split_at(cut);
        out.push(a);
        x = b;
    }
    // The encoder needs a little sound to work with.
    if x.len() >= RATE / 5 || out.is_empty() {
        out.push(x);
    }
    out
}

/// Windowed-sinc resampling.
fn resample(x: &[f32], from: usize, to: usize) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let step = from as f64 / to as f64;
    let cut = (1.0 / step).min(1.0) * 0.95;
    let half = (16.0 / cut).ceil();
    (0..(x.len() as f64 / step) as usize)
        .map(|i| {
            let c = i as f64 * step;
            let (a, b) = ((c - half).ceil().max(0.0) as usize, ((c + half) as usize).min(x.len().saturating_sub(1)));
            let sum: f64 = (a..=b)
                .map(|j| {
                    let d = j as f64 - c;
                    let t = std::f64::consts::PI * d * cut;
                    let sinc = if t.abs() < 1e-9 { 1.0 } else { t.sin() / t };
                    x[j] as f64 * sinc * cut * (0.5 + 0.5 * (std::f64::consts::PI * d / half).cos())
                })
                .sum();
            sum as f32
        })
        .collect()
}

/// The typical pitch of a voice in Hz.
fn pitch(sound: &[f32]) -> Option<f32> {
    const HZ: f32 = 8000.0;
    let x: Vec<f32> = sound.chunks_exact(3).map(|c| (c[0] + c[1] + c[2]) / 3.0).collect();
    let floor = loudness(&x) * 0.5;
    let mut found: Vec<f32> = x
        .windows(640)
        .step_by(160)
        .filter(|w| loudness(w) > floor)
        .filter_map(|w| {
            let score = |lag: usize| {
                let (a, b) = (&w[..w.len() - lag], &w[lag..]);
                let dot = |p: &[f32], q: &[f32]| p.iter().zip(q).map(|(p, q)| p * q).sum::<f32>();
                dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-9)
            };
            // From 400 down to 65 Hz. The shortest good lag wins, or low voices would be heard an octave down.
            let s: Vec<f32> = (20..=123).map(score).collect();
            let best = s.iter().copied().fold(0.0, f32::max);
            let i = (1..s.len() - 1).find(|i| s[*i] > best * 0.9 && s[*i] >= s[i - 1] && s[*i] >= s[i + 1])?;
            (best > 0.6).then_some(HZ / (i + 20) as f32)
        })
        .collect();
    if found.len() < 10 {
        return None;
    }
    found.sort_by(f32::total_cmp);
    Some(found[found.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: usize, secs: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).map(|i| (1..5).map(|k| (i as f32 * hz * k as f32 * std::f32::consts::TAU / rate as f32).sin() / k as f32).sum::<f32>() * 0.2).collect()
    }
    #[test]
    fn hears_pitch() {
        for hz in [90.0, 130.0, 210.0, 280.0] {
            let p = pitch(&tone(hz, RATE, 2.0)).unwrap();
            assert!((p / hz).ln().abs() < 0.04, "{hz} heard as {p}");
        }
        assert!(pitch(&vec![0.0; RATE * 2]).is_none());
    }
    #[test]
    fn resampling_keeps_the_sound() {
        let (a, b) = (resample(&tone(200.0, 44100, 1.0), 44100, RATE), tone(200.0, RATE, 1.0));
        assert!(a.len().abs_diff(b.len()) <= 1);
        let worst = (200..RATE - 200).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
        assert!(worst < 0.01, "{worst}");
    }
    #[test]
    fn long_speech_is_cut_in_pauses() {
        let mut x = tone(150.0, RATE, 21.0);
        x[8 * RATE..8 * RATE + 3000].fill(0.0);
        let p = pieces(&x);
        assert_eq!(p.iter().map(|p| p.len()).sum::<usize>(), x.len());
        assert!(p.iter().all(|p| p.len() <= PIECE) && (8 * RATE..8 * RATE + 3000).contains(&p[0].len()));
    }
    #[test]
    fn prints_survive_saving() {
        let p = Print { tokens: vec![1, 6560], speaker: vec![0.5; SPEAKER], features: vec![-1.5; MELS * 3] };
        let (b, q) = (p.save(), Print::load(&p.save()).unwrap());
        assert_eq!((q.tokens, q.speaker, q.features), (p.tokens, p.speaker, p.features));
        assert!(Print::load(&b[..b.len() - 1]).is_err() && Print::load(b"AFV1\xff\xff\xff\xff").is_err() && Print::load(b"").is_err());
    }

    /// AIFAMILY_VOICES=<data>/voices, optionally AIFAMILY_SAMPLE=<24 kHz mono 16-bit WAV>:
    /// cargo test --release real_voices -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "needs the downloaded voices"]
    async fn real_voices() {
        let dir = PathBuf::from(std::env::var_os("AIFAMILY_VOICES").unwrap());
        let speech = crate::speech::Speech::new(dir.clone(), Default::default());
        for v in 0..crate::speech::VOICES {
            let (en, r) = speech.say("Hello there, how was your day? I was just thinking about you and wondering.".into(), "en", v, 1.0).await.unwrap();
            let (hi, _) = speech.say("नमस्ते, आज तुम्हारा दिन कैसा रहा? मैं अभी तुम्हारे बारे में ही सोच रहा था।".into(), "hi", v, 1.0).await.unwrap();
            println!("voice {v}: {:?} {:?} Hz", pitch(&resample(&en, r as usize, RATE)), pitch(&resample(&hi, r as usize, RATE)));
        }
        let Some(sample) = std::env::var_os("AIFAMILY_SAMPLE") else { return };
        let b = std::fs::read(&sample).unwrap();
        let sound = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
        let clones = Clones::new(dir.join("copy"), Default::default());
        let t = std::time::Instant::now();
        let (print, base) = clones.study(sound).await.unwrap();
        println!("studied in {:?}: {} bytes, base voice {base}", t.elapsed(), print.len());
        let file = PathBuf::from(sample).with_extension("voice");
        std::fs::write(&file, print).unwrap();
        for (lang, text) in [("hi", "अरे, तुम कब आए? मैं तुम्हारा ही इंतज़ार कर रहा था, आओ बैठो और चाय पियो।"), ("en", "Hey, when did you get here? I was just waiting for you, come and sit down.")] {
            let (s, r) = speech.say(text.into(), lang, base, 1.0).await.unwrap();
            let t = std::time::Instant::now();
            let (out, r) = clones.wear(file.clone(), s, r).await.unwrap();
            println!("{lang}: {:?} for {:.1} s", t.elapsed(), out.len() as f32 / r as f32);
            std::fs::write(file.with_extension(format!("{lang}.wav")), crate::speech::wav(&out, r)).unwrap();
        }
    }
}
