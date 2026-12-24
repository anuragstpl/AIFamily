//! Listening to Hindi: AI4Bharat's IndicConformer running in-process through sherpa-onnx.
//! Whisper small gets most Hindi words wrong; this gets nearly all of them right, and faster.
use crate::download::{File, Progress, fetch_all};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FILES: [File; 2] = [
    File {
        id: "Hindi words",
        file: "tokens.txt",
        url: "https://huggingface.co/meetsync/indic-conformer-onnx-sherpa/resolve/e19ba0d2f49c243fe4ce79ae3334526a03e753ae/tokens.txt",
        sha: "743aeb755c4489bc734a6705578552b072ffb45055aeeb5db19ae7761a424882",
        mb: 0,
    },
    File {
        id: "Hindi listening",
        file: "model.int8.onnx",
        url: "https://huggingface.co/meetsync/indic-conformer-onnx-sherpa/resolve/e19ba0d2f49c243fe4ce79ae3334526a03e753ae/model.int8.onnx",
        sha: "b99a01834cd1a72cd9be682a0b9543df6b152ef7dfceba88d3dbf59fbb77075d",
        mb: 197,
    },
];

pub struct Hindi {
    dir: PathBuf,
    http: reqwest::Client,
    pub progress: Progress,
    engine: Arc<Mutex<Option<OfflineRecognizer>>>,
}
impl Hindi {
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
        self.progress.end(fetch_all(&FILES, &self.http, &self.dir, &self.progress).await);
        self.warm();
    }
    /// Loads the model ahead of the first sentence.
    pub fn warm(&self) {
        if self.installed() {
            let (dir, engine) = (self.dir.clone(), self.engine.clone());
            tokio::task::spawn_blocking(move || {
                let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
                if e.is_none() {
                    *e = load(&dir).inspect_err(|e| tracing::warn!("{e:#}")).ok();
                }
            });
        }
    }
    pub async fn hear(&self, wav: Vec<u8>) -> Result<String> {
        let sound = samples(&wav)?;
        let (dir, engine) = (self.dir.clone(), self.engine.clone());
        tokio::task::spawn_blocking(move || {
            let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
            if e.is_none() {
                *e = Some(load(&dir)?);
            }
            let e = e.as_ref().unwrap();
            let s = e.create_stream();
            s.accept_waveform(16000, &sound);
            e.decode(&s);
            Ok(s.get_result().map(|r| r.text.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default())
        })
        .await?
    }
}

fn load(dir: &Path) -> Result<OfflineRecognizer> {
    let f = |i: usize| Some(dir.join(FILES[i].file).to_string_lossy().into_owned());
    let mut c = OfflineRecognizerConfig::default();
    c.model_config.tokens = f(0);
    c.model_config.nemo_ctc.model = f(1);
    c.model_config.num_threads = std::thread::available_parallelism().map_or(2, |n| n.get() as i32 / 2).clamp(1, 4);
    OfflineRecognizer::create(&c).context("Hindi listening could not start.")
}

/// The app records 16 kHz mono 16-bit sound with a plain 44-byte header.
fn samples(wav: &[u8]) -> Result<Vec<f32>> {
    let n = |a: usize| u16::from_le_bytes([wav[a], wav[a + 1]]);
    ensure!(wav.len() > 44 && (n(20), n(22), n(24), n(26), n(34)) == (1, 1, 16000, 0, 16), "Expected 16 kHz mono 16-bit WAV audio.");
    Ok(wav[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_only_the_sound_the_app_records() {
        let wav = crate::speech::wav(&[0.0, 0.5, -1.0], 16000);
        let s = super::samples(&wav).unwrap();
        assert_eq!(s.len(), 3);
        assert!((s[1] - 0.5).abs() < 0.001 && s[2] < -0.99);
        assert!(super::samples(&crate::speech::wav(&[0.0], 24000)).is_err());
        assert!(super::samples(b"RIFF").is_err());
    }
}
