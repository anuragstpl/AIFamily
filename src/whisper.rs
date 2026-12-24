//! Local speech recognition: downloads the official whisper.cpp build and a model once,
//! then keeps a whisper-server child process on the loopback interface.
use crate::download::{File, Progress};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

const ENGINE: File = File {
    id: "engine",
    file: "whisper-b5907-x64.zip",
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    sha: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    mb: 9,
};
const MODELS: [File; 3] = [
    File {
        id: "base",
        file: "ggml-base-q5_1.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin",
        sha: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
        mb: 60,
    },
    File {
        id: "small",
        file: "ggml-small-q5_1.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        sha: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        mb: 190,
    },
    File {
        id: "turbo",
        file: "ggml-large-v3-turbo-q5_0.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        sha: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        mb: 574,
    },
];
/// Only decides which language is being spoken, in a fraction of the time the others need.
const SCOUT: File = File {
    id: "scout",
    file: "ggml-tiny-q5_1.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin",
    sha: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
    mb: 31,
};
const SERVER: &str = if cfg!(windows) { "whisper-server.exe" } else { "whisper-server" };

#[derive(Serialize)]
pub struct ModelInfo {
    id: &'static str,
    mb: u32,
    installed: bool,
}
#[derive(Serialize)]
pub struct Status {
    engine: bool,
    models: Vec<ModelInfo>,
    /// 0..100 while a download is running.
    progress: Option<u8>,
    error: Option<String>,
}

struct Running {
    model: String,
    port: u16,
    child: Child,
}
pub struct Whisper {
    dir: PathBuf,
    http: reqwest::Client,
    running: Mutex<Option<Running>>,
    scout: Mutex<Option<Running>>,
    pub progress: Progress,
}

fn model(id: &str) -> Result<&'static File> {
    MODELS.iter().chain([&SCOUT]).find(|m| m.id == id).context("Unknown speech model.")
}

impl Whisper {
    pub fn new(dir: PathBuf, http: reqwest::Client) -> Self {
        Self { dir, http, running: Mutex::new(None), scout: Mutex::new(None), progress: Progress::default() }
    }
    fn server(&self) -> PathBuf {
        self.dir.join("bin").join(SERVER)
    }
    pub fn status(&self) -> Status {
        let p = self.progress.get();
        Status {
            engine: self.server().is_file(),
            models: MODELS.iter().map(|m| ModelInfo { id: m.id, mb: m.mb, installed: self.dir.join(m.file).is_file() }).collect(),
            progress: p.0,
            error: p.1,
        }
    }
    pub async fn install(&self, id: String) {
        self.progress.end(self.install_inner(&id).await);
    }
    async fn install_inner(&self, id: &str) -> Result<()> {
        let m = model(id)?;
        tokio::fs::create_dir_all(&self.dir).await?;
        if !self.server().is_file() {
            if !cfg!(all(windows, target_arch = "x86_64")) {
                bail!("Automatic setup supports 64-bit Windows. Put whisper-server in {}.", self.dir.join("bin").display());
            }
            let zip = self.dir.join(ENGINE.file);
            ENGINE.fetch(&self.http, &zip, &self.progress).await?;
            let out = self.dir.join("bin");
            let (z, o) = (zip.clone(), out.clone());
            tokio::task::spawn_blocking(move || unpack(&z, &o)).await??;
            tokio::fs::remove_file(zip).await.ok();
        }
        let path = self.dir.join(m.file);
        if !path.is_file() {
            m.fetch(&self.http, &path, &self.progress).await?;
        }
        let scout = self.dir.join(SCOUT.file);
        if !scout.is_file() {
            SCOUT.fetch(&self.http, &scout, &self.progress).await?;
        }
        Ok(())
    }
    async fn start(&self, id: &str) -> Result<Running> {
        let m = model(id)?;
        let path = self.dir.join(m.file);
        if !self.server().is_file() || !path.is_file() {
            bail!("Speech recognition isn't set up yet. Open Settings to install it.");
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(2, 8));
        let mut cmd = Command::new(self.server());
        cmd.arg("-m").arg(&path).args(["--host", "127.0.0.1", "--port", &port.to_string(), "-t", &threads.to_string()]);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        cmd.kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = cmd.spawn().context("Could not start the speech engine")?;
        for _ in 0..150 {
            if let Some(s) = child.try_wait()? {
                bail!("The speech engine stopped while starting ({s}).");
            }
            let ping = self.http.get(format!("http://127.0.0.1:{port}/")).timeout(Duration::from_secs(2)).send().await;
            if ping.is_ok() {
                return Ok(Running { model: id.into(), port, child });
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        bail!("The speech engine took too long to start.")
    }

    /// Which of `languages` is being spoken.
    pub async fn language<'a>(&self, wav: &[u8], id: &str, languages: &[&'a str]) -> Result<&'a str> {
        if let [one] = languages {
            return Ok(one);
        }
        let mut slot = self.running.lock().await;
        let port = self.ready(&mut slot, id).await?;
        Ok(match languages {
            _ if self.dir.join(SCOUT.file).is_file() => {
                let mut scout = self.scout.lock().await;
                let small = self.ready(&mut scout, SCOUT.id).await?;
                let mut v = self.ask(small, wav.to_vec(), "auto", "", 256).await?;
                // An Indian accent makes English sound a little like Hindi: let the better model decide.
                if languages.contains(&"en") && (0.12..0.6).contains(&english(&v)) {
                    v = self.ask(port, wav.to_vec(), "auto", "", 384).await?;
                }
                choose(&v, languages)
            }
            _ => choose(&self.ask(port, wav.to_vec(), "auto", "", 0).await?, languages),
        })
    }
    /// `names` biases recognition toward the names of the people in the app.
    pub async fn transcribe(&self, wav: Vec<u8>, id: &str, language: &str, names: &str) -> Result<String> {
        let mut slot = self.running.lock().await;
        let port = self.ready(&mut slot, id).await?;
        let window = window(wav.len());
        Ok(tidy(self.ask(port, wav, language, names, window).await?["text"].as_str().unwrap_or("")))
    }
    /// Starts the engine ahead of the first sentence.
    pub async fn warm(&self, id: &str) {
        for (slot, id) in [(&self.running, id), (&self.scout, SCOUT.id)] {
            if let (Ok(mut slot), true) = (slot.try_lock(), model(id).is_ok_and(|m| self.dir.join(m.file).is_file())) {
                if let Err(e) = self.ready(&mut slot, id).await {
                    tracing::warn!("{e:#}");
                }
            }
        }
    }
    async fn ready(&self, slot: &mut Option<Running>, id: &str) -> Result<u16> {
        let alive = slot.as_mut().is_some_and(|r| r.model == id && matches!(r.child.try_wait(), Ok(None)));
        if !alive {
            *slot = None; // kills the previous process
            *slot = Some(self.start(id).await?);
        }
        slot.as_ref().map(|r| r.port).ok_or_else(|| anyhow!("speech engine missing"))
    }
    async fn ask(&self, port: u16, wav: Vec<u8>, lang: &str, names: &str, window: usize) -> Result<serde_json::Value> {
        let form = reqwest::multipart::Form::new()
            .part("file", reqwest::multipart::Part::bytes(wav).file_name("speech.wav").mime_str("audio/wav")?)
            .text("language", lang.to_string())
            .text("prompt", names.to_string())
            .text("temperature", "0")
            .text("temperature_inc", "0.4") // at most two more tries when it gets stuck
            .text("audio_ctx", window.to_string())
            .text("response_format", if lang == "auto" { "verbose_json" } else { "json" });
        let v: serde_json::Value = self
            .http
            .post(format!("http://127.0.0.1:{port}/inference"))
            .timeout(Duration::from_secs(120))
            .multipart(form)
            .send()
            .await
            .context("The speech engine did not answer")?
            .error_for_status()?
            .json()
            .await?;
        if let Some(e) = v["error"].as_str() {
            bail!("Speech engine: {e}");
        }
        Ok(v)
    }

    /// Called right before the process exits, when destructors will not run.
    pub fn shutdown(&self) {
        for slot in [&self.running, &self.scout] {
            if let Ok(mut r) = slot.try_lock() {
                if let Some(r) = r.as_mut() {
                    let _ = r.child.start_kill();
                }
            }
        }
    }
}

/// How much sound to look at, in Whisper's steps of 20 ms. It would otherwise work through 30 seconds every time.
fn window(wav: usize) -> usize {
    let steps = wav / (16000 * 2 / 50);
    if steps > 1300 { 0 } else { (steps + 128).next_multiple_of(64).max(384) }
}

fn english(v: &serde_json::Value) -> f64 {
    v["language_probabilities"]["en"].as_f64().unwrap_or(0.0)
}

/// Which of the languages the user speaks this is. Whisper is sure of itself with English, but splits Hindi between
/// Hindi, Urdu, Nepali and others, so English has to win outright.
fn choose<'a>(v: &serde_json::Value, languages: &[&'a str]) -> &'a str {
    let p = |l: &str| v["language_probabilities"][l].as_f64().unwrap_or(0.0);
    let others = languages.iter().copied().filter(|l| *l != "en").max_by(|a, b| p(a).total_cmp(&p(b)));
    match others {
        Some(l) if !languages.contains(&"en") || english(v) < 0.3 => l,
        _ => "en",
    }
}

/// Whisper sometimes gets stuck and repeats a syllable or a word to the end. Everything from there on is noise.
fn unstick(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    for at in 0..c.len() {
        for n in 1..=12 {
            if c.len() >= at + n * 6 && (at + n..at + n * 6).all(|i| c[i] == c[i - n]) && c[at..at + n].iter().any(|x| x.is_alphabetic()) {
                return c[..at].iter().collect::<String>().trim_end().to_string();
            }
        }
    }
    text.into()
}

/// Drop whisper's annotations for non-speech: [BLANK_AUDIO], (music), *sighs*.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut close = None;
    for c in text.chars() {
        match (close, c) {
            (Some(x), c) if c == x => close = None,
            (Some(_), _) => {}
            (None, '[') => close = Some(']'),
            (None, '(') => close = Some(')'),
            (None, '*') => close = Some('*'),
            (None, '♪') => {}
            (None, c) => out.push(c),
        }
    }
    let out = unstick(&out.split_whitespace().collect::<Vec<_>>().join(" "));
    if out.chars().any(char::is_alphanumeric) { out } else { String::new() }
}

fn unpack(zip: &Path, out: &Path) -> Result<()> {
    let tmp = out.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        // Flatten to bare file names, so nothing can land outside the folder.
        let Some(name) = f.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_owned())) else { continue };
        let n = name.to_string_lossy();
        if f.is_file() && (n == SERVER || (n.ends_with(".dll") && (n.starts_with("ggml") || n == "whisper.dll"))) {
            std::io::copy(&mut f, &mut std::fs::File::create(tmp.join(&name))?)?;
        }
    }
    let _ = std::fs::remove_dir_all(out);
    std::fs::rename(tmp, out).context("installing the speech engine")
}

#[cfg(test)]
mod tests {
    use super::choose;

    #[test]
    fn tidy() {
        assert_eq!(super::tidy(" [BLANK_AUDIO]\n"), "");
        assert_eq!(super::tidy(" Hey Priya,\n how are you? (music)"), "Hey Priya, how are you?");
        assert_eq!(super::tidy(" . "), "");
    }

    #[test]
    fn keeps_to_the_languages_spoken() {
        let v = |p| serde_json::json!({ "language_probabilities": p });
        let hindi = v(serde_json::json!({ "ur": 0.4, "ne": 0.2, "en": 0.05, "hi": 0.04 }));
        assert_eq!(choose(&hindi, &["en", "hi"]), "hi");
        assert_eq!(choose(&hindi, &["en", "hi", "ur"]), "ur");
        assert_eq!(choose(&hindi, &["ta", "hi"]), "hi");
        assert_eq!(choose(&v(serde_json::json!({ "en": 0.9, "hi": 0.01 })), &["hi", "en"]), "en");
    }
    #[test]
    fn stuck_syllables_are_dropped() {
        assert_eq!(super::tidy("अज़ो का मानना है काईवावावावावावावावा"), "अज़ो का मानना है काई");
        assert_eq!(super::tidy("yes go go go go go go go go"), "yes");
        assert_eq!(super::tidy("No no no, I said 1000000."), "No no no, I said 1000000.");
        assert_eq!(super::tidy("हाँ हाँ हाँ, ठीक है"), "हाँ हाँ हाँ, ठीक है");
    }
    #[test]
    fn looks_no_further_than_the_sound() {
        let secs = |s: usize| super::window(44 + s * 32000);
        assert_eq!((secs(2), secs(7), secs(29)), (384, 512, 0));
        assert!((1..26).all(|s| secs(s) >= s * 50 + 64 && secs(s) <= 1500));
    }
}
