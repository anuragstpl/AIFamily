//! Portraits of people who do not exist, made on this computer by SD-Turbo running in stable-diffusion.cpp.
//! What to draw is chosen from fixed lists, so nobody real can be asked for.
use crate::download::{File, Progress, fetch_all};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const ENGINE: File = File {
    id: "picture engine",
    file: "sd-1288-cpu.zip",
    url: "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1288-addada6/sd-master-addada6-bin-win-cpu-x64.zip",
    sha: "1b4df16a19a3ad21e327b58f4ef087cde297f7928835be262f0dde601d6bc1f9",
    mb: 21,
};
const MODELS: [File; 2] = [
    File {
        id: "picture model",
        file: "sd_turbo-f16-q8_0.gguf",
        url: "https://huggingface.co/Green-Sky/SD-Turbo-GGUF/resolve/19a31586d02d64a73b4419bc193b3ecfaf38e1f0/sd_turbo-f16-q8_0.gguf",
        sha: "d50be7655f0a554cf8041c145d88b210bd5f3c545423119dee62ae08cae51580",
        mb: 2024,
    },
    File {
        id: "picture model",
        file: "taesd.safetensors",
        url: "https://huggingface.co/madebyollin/taesd/resolve/614f76814bbe30edbe2e627ace1c2234c81a2c0e/diffusion_pytorch_model.safetensors",
        sha: "db169d69145ec4ff064e49d99c95fa05d3eb04ee453de35824a6d0f325513549",
        mb: 10,
    },
];
const TOOL: &str = "sd-cli.exe";

/// Blurred head-and-shoulders shapes to draw over. Without them heads get cut off and some faces have three eyes.
/// Women then men, each in light, medium and dark skin.
const GUIDES: [&[u8]; 6] = [
    include_bytes!("../assets/guides/w1.png"),
    include_bytes!("../assets/guides/w2.png"),
    include_bytes!("../assets/guides/w3.png"),
    include_bytes!("../assets/guides/m1.png"),
    include_bytes!("../assets/guides/m2.png"),
    include_bytes!("../assets/guides/m3.png"),
];

const LOOKS: [(&str, &str); 8] = [
    ("south-asian", "Indian"),
    ("east-asian", "East Asian"),
    ("southeast-asian", "Southeast Asian"),
    ("middle-eastern", "Middle Eastern"),
    ("african", "Black African"),
    ("european", "white European"),
    ("latin", "Latin American"),
    ("mixed", "mixed-race"),
];
const HAIR: [(&str, &str); 7] = [
    ("short", "short neat hair"),
    ("long", "long hair"),
    ("curly", "curly hair"),
    ("tied", "hair tied back"),
    ("grey", "grey hair"),
    ("bald", "a bald head"),
    ("headscarf", "a headscarf"),
];
const EXTRAS: [(&str, &str); 4] = [("glasses", "clear glasses"), ("beard", "a trimmed beard"), ("moustache", "a moustache"), ("earrings", "small earrings")];

#[derive(Deserialize)]
pub struct Who {
    woman: bool,
    age: u32,
    look: String,
    #[serde(default)]
    hair: String,
    #[serde(default)]
    extras: Vec<String>,
}
impl Who {
    fn prompt(&self) -> Result<String> {
        ensure!((18..=90).contains(&self.age), "Choose an age from 18 to 90.");
        let pick = |list: &[(&str, &'static str)], key: &str| list.iter().find(|x| x.0 == key).map(|x| x.1);
        let look = pick(&LOOKS, &self.look).context("Choose a background from the list.")?;
        let mut with: Vec<&str> = pick(&HAIR, &self.hair).into_iter().collect();
        with.extend(self.extras.iter().filter_map(|e| pick(&EXTRAS, e)));
        let with = if with.is_empty() { String::new() } else { format!(" with {}", with.join(" and ")) };
        Ok(format!(
            "passport photo of a {} year old {look} {}{with}, front view, looking straight into the camera, symmetrical face, warm gentle smile with closed lips, \
             head and shoulders, entire head and hair visible with space above, centered, plain light grey background, wearing a plain shirt, real photograph",
            self.age,
            if self.woman { "woman" } else { "man" },
        ))
    }
    fn guide(&self) -> &'static [u8] {
        let tone = match self.look.as_str() {
            "european" | "east-asian" => 0,
            "african" => 2,
            _ => 1,
        };
        GUIDES[if self.woman { tone } else { 3 + tone }]
    }
}

pub struct People {
    dir: PathBuf,
    http: reqwest::Client,
    pub progress: Progress,
    /// One picture at a time.
    busy: Mutex<()>,
    last: std::sync::Mutex<Option<Instant>>,
}
impl People {
    pub fn new(dir: PathBuf, http: reqwest::Client) -> Self {
        Self { dir, http, progress: Progress::default(), busy: Mutex::new(()), last: Default::default() }
    }
    fn tool(&self) -> PathBuf {
        self.dir.join("bin").join(TOOL)
    }
    fn installed(&self) -> bool {
        self.tool().is_file() && MODELS.iter().all(|m| self.dir.join(m.file).is_file())
    }
    pub fn status(&self) -> Value {
        let (progress, error) = self.progress.get();
        json!({ "installed": self.installed(), "mb": ENGINE.mb + MODELS.iter().map(|m| m.mb).sum::<u32>(), "progress": progress, "error": error })
    }
    pub async fn install(&self) {
        self.progress.end(self.install_inner().await);
    }
    async fn install_inner(&self) -> Result<()> {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            bail!("Making up people needs 64-bit Windows.");
        }
        tokio::fs::create_dir_all(&self.dir).await?;
        if !self.tool().is_file() {
            let zip = self.dir.join(ENGINE.file);
            ENGINE.fetch(&self.http, &zip, &self.progress).await?;
            let (z, out) = (zip.clone(), self.dir.join("bin"));
            tokio::task::spawn_blocking(move || unpack(&z, &out)).await??;
            tokio::fs::remove_file(zip).await.ok();
        }
        fetch_all(&MODELS, &self.http, &self.dir, &self.progress).await
    }
    /// A face is being drawn, or was a moment ago and the next one may follow. Drawing needs the memory and the
    /// processor to itself, so 3D heads wait for it.
    pub fn drawing(&self) -> bool {
        self.busy.try_lock().is_err() || self.last.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(20))
    }
    /// Draws one person; returns a PNG.
    pub async fn face(&self, who: &Who) -> Result<Vec<u8>> {
        let prompt = who.prompt()?;
        ensure!(self.installed(), "The picture maker isn't installed yet.");
        let _one = self.busy.lock().await;
        let out = self.dir.join(format!("{:016x}.png", rand::random::<u64>()));
        let guide = out.with_extension("guide.png");
        tokio::fs::write(&guide, who.guide()).await?;
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(1, 8);
        let mut cmd = tokio::process::Command::new(self.tool());
        cmd.arg("-m").arg(self.dir.join(MODELS[0].file)).arg("--taesd").arg(self.dir.join(MODELS[1].file)).arg("-i").arg(&guide).arg("-o").arg(&out);
        cmd.args(["-p", &prompt, "--steps", "3", "--strength", "0.8", "--cfg-scale", "1", "-W", "512", "-H", "512"]);
        cmd.args(["-s", &rand::random_range(1..i32::MAX).to_string(), "-t", &threads.to_string()]);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_4000); // no window, below normal priority
        let done = tokio::time::timeout(Duration::from_secs(240), cmd.status()).await;
        *self.last.lock().unwrap() = Some(Instant::now());
        let png = tokio::fs::read(&out).await;
        tokio::fs::remove_file(&out).await.ok();
        tokio::fs::remove_file(&guide).await.ok();
        let status = done.context("Making the picture took too long. Close some programs and try again.")?.context("The picture maker could not start")?;
        ensure!(status.success(), "The picture maker stopped. It needs about 3 GB of free memory.");
        png.context("The picture maker made no picture.")
    }
}

/// Only the program, its libraries and licences, flattened into one folder.
fn unpack(zip: &Path, to: &Path) -> Result<()> {
    let tmp = to.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let mut z = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(name) = f.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())) else { continue };
        if f.is_file() && (name == TOOL || name.ends_with(".dll") || name.ends_with(".txt")) {
            std::io::copy(&mut f, &mut std::fs::File::create(tmp.join(name))?)?;
        }
    }
    ensure!(tmp.join(TOOL).is_file(), "The picture engine download is incomplete.");
    let _ = std::fs::remove_dir_all(to);
    std::fs::rename(tmp, to).context("installing the picture engine")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn who(age: u32, look: &str, hair: &str) -> Who {
        Who { woman: true, age, look: look.into(), hair: hair.into(), extras: vec!["glasses".into(), "a celebrity".into()] }
    }
    #[tokio::test]
    async fn heads_wait_for_faces() {
        let p = People::new(PathBuf::new(), Default::default());
        assert!(!p.drawing());
        let one = p.busy.lock().await;
        assert!(p.drawing());
        drop(one);
        assert!(!p.drawing());
        *p.last.lock().unwrap() = Some(Instant::now());
        assert!(p.drawing());
    }
    #[test]
    fn prompts_come_from_the_lists() {
        let p = who(60, "south-asian", "grey").prompt().unwrap();
        assert!(p.contains("60 year old Indian woman with grey hair and clear glasses, front view") && !p.contains("celebrity"), "{p}");
        assert!(!who(30, "latin", "someone famous").prompt().unwrap().contains("famous"));
        assert!(who(17, "latin", "").prompt().is_err() && who(30, "a named person", "").prompt().is_err());
    }
}
