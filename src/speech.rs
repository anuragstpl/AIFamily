//! Natural voices: Supertonic 3 running in-process through sherpa-onnx. Nothing leaves the computer.
use crate::download::{File, Progress};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sherpa_onnx::{GenerationConfig, OfflineTts, OfflineTtsConfig};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PACK: File = File {
    id: "voice",
    file: "supertonic-3.tar.bz2",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2",
    sha: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
    mb: 128,
};
const PARTS: [&str; 8] = [
    "duration_predictor.int8.onnx", "text_encoder.int8.onnx", "vector_estimator.int8.onnx", "vocoder.int8.onnx",
    "tts.json", "unicode_indexer.bin", "voice.bin", "LICENSE",
];
const LANGUAGES: [&str; 31] = [
    "en", "ko", "ja", "ar", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it", "lt", "lv", "nl", "pl",
    "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi",
];
pub const VOICES: i32 = 10;

pub struct Speech {
    dir: PathBuf,
    http: reqwest::Client,
    pub progress: Progress,
    engine: Arc<Mutex<Option<OfflineTts>>>,
}
impl Speech {
    pub fn new(dir: PathBuf, http: reqwest::Client) -> Self {
        Self { dir, http, progress: Progress::default(), engine: Default::default() }
    }
    fn model(&self) -> PathBuf {
        self.dir.join("supertonic-3")
    }
    pub fn status(&self) -> Value {
        let (progress, error) = self.progress.get();
        json!({ "installed": self.model().is_dir(), "mb": PACK.mb, "progress": progress, "error": error, "languages": LANGUAGES })
    }
    pub async fn install(&self) {
        let r = async {
            tokio::fs::create_dir_all(&self.dir).await?;
            if !self.model().is_dir() {
                let (tar, to) = (self.dir.join(PACK.file), self.model());
                PACK.fetch(&self.http, &tar, &self.progress).await?;
                let from = tar.clone();
                tokio::task::spawn_blocking(move || unpack(&from, &to)).await??;
                tokio::fs::remove_file(tar).await.ok();
            }
            anyhow::Ok(())
        };
        self.progress.end(r.await);
        self.warm();
    }
    /// Loads the voices ahead of the first sentence, which would otherwise have to wait for them.
    pub fn warm(&self) {
        let (dir, engine) = (self.model(), self.engine.clone());
        if dir.is_dir() {
            tokio::task::spawn_blocking(move || {
                let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
                if e.is_none() {
                    *e = load(&dir).inspect_err(|e| tracing::warn!("{e:#}")).ok();
                }
            });
        }
    }
    /// Speaks one short text; returns the samples and their rate.
    pub async fn say(&self, text: String, language: &str, voice: i32, speed: f32) -> Result<(Vec<f32>, u32)> {
        ensure!(LANGUAGES.contains(&language), "There is no natural voice for this language.");
        ensure!((0..VOICES).contains(&voice), "Unknown voice.");
        ensure!(text.chars().count() <= 2000, "That is too long to say at once.");
        ensure!(self.model().is_dir(), "Natural voices aren't installed yet.");
        let (dir, engine, language) = (self.model(), self.engine.clone(), language.to_string());
        tokio::task::spawn_blocking(move || {
            let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
            if e.is_none() {
                *e = Some(load(&dir)?);
            }
            let config = GenerationConfig {
                sid: voice,
                speed: speed.clamp(0.5, 2.0),
                silence_scale: 0.2,
                num_steps: 5,
                extra: Some(HashMap::from([("lang".to_string(), json!(language))])),
                ..Default::default()
            };
            let audio = e.as_ref().unwrap().generate_with_config(&text, &config, None::<fn(&[f32], f32) -> bool>);
            let audio = audio.context("The voice could not say that.")?;
            Ok((audio.samples().to_vec(), audio.sample_rate() as u32))
        })
        .await?
    }
}

fn load(dir: &Path) -> Result<OfflineTts> {
    let f = |n: &str| Some(dir.join(n).to_string_lossy().into_owned());
    let mut c = OfflineTtsConfig::default();
    c.model.num_threads = std::thread::available_parallelism().map_or(2, |n| n.get() as i32 / 2).clamp(1, 4);
    c.max_num_sentences = 1;
    let m = &mut c.model.supertonic;
    m.duration_predictor = f(PARTS[0]);
    m.text_encoder = f(PARTS[1]);
    m.vector_estimator = f(PARTS[2]);
    m.vocoder = f(PARTS[3]);
    m.tts_json = f(PARTS[4]);
    m.unicode_indexer = f(PARTS[5]);
    m.voice_style = f(PARTS[6]);
    OfflineTts::create(&c).context("The voice engine could not start.")
}

pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let n = samples.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + n as usize);
    w.extend(b"RIFF");
    w.extend((36 + n).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend(rate.to_le_bytes());
    w.extend((rate * 2).to_le_bytes());
    w.extend(b"\x02\0\x10\0data");
    w.extend(n.to_le_bytes());
    w.extend(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    w
}

fn unpack(tar: &Path, to: &Path) -> Result<()> {
    let tmp = to.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let mut left = PARTS.to_vec();
    for f in tar::Archive::new(bzip2::read::BzDecoder::new(std::fs::File::open(tar)?)).entries()? {
        let mut f = f?;
        // Only known file names, flattened, so nothing can land outside the folder.
        let name = f.path()?.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(i) = left.iter().position(|p| *p == name).filter(|_| f.header().entry_type().is_file()) {
            std::io::copy(&mut f, &mut std::fs::File::create(tmp.join(left.remove(i)))?)?;
        }
    }
    if !left.is_empty() {
        bail!("The voice download is missing {}.", left.join(", "));
    }
    std::fs::rename(tmp, to).context("installing the voices")
}

#[cfg(test)]
mod tests {
    #[test]
    fn wav_header() {
        let w = super::wav(&[0.0, 1.0, -2.0], 44100);
        assert_eq!((w.len(), &w[..4], &w[36..40]), (50, &b"RIFF"[..], &b"data"[..]));
        assert_eq!(i16::from_le_bytes([w[46], w[47]]), 32767);
        assert_eq!(i16::from_le_bytes([w[48], w[49]]), -32767);
    }
}
