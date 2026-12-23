//! Downloads of large files that are checked before they are used.
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// One download at a time: percentage while running, then the error, if any.
#[derive(Default)]
pub struct Progress(Mutex<(Option<u8>, Option<String>)>);
impl Progress {
    /// Claims the slot; false when a download is already running.
    pub fn begin(&self) -> bool {
        let mut p = self.0.lock().unwrap();
        let free = p.0.is_none();
        if free {
            *p = (Some(0), None);
        }
        free
    }
    pub fn end(&self, r: Result<()>) {
        *self.0.lock().unwrap() = (None, r.err().map(|e| format!("{e:#}")));
    }
    pub fn get(&self) -> (Option<u8>, Option<String>) {
        self.0.lock().unwrap().clone()
    }
}

pub struct File {
    pub id: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub sha: &'static str,
    pub mb: u32,
}
/// Downloads whatever is missing from `dir`, with one percentage for all of it.
pub async fn fetch_all(files: &[File], http: &reqwest::Client, dir: &Path, progress: &Progress) -> Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let missing: Vec<&File> = files.iter().filter(|f| !dir.join(f.file).is_file()).collect();
    let whole = missing.iter().map(|f| f.mb as u64).sum();
    let mut before = 0;
    for f in missing {
        f.fetch_part(http, &dir.join(f.file), progress, before, whole).await?;
        before += f.mb as u64;
    }
    Ok(())
}

impl File {
    pub async fn fetch(&self, http: &reqwest::Client, to: &Path, progress: &Progress) -> Result<()> {
        self.fetch_part(http, to, progress, 0, 0).await
    }
    /// `before` and `whole` (in MB) place this file within a larger download; 0 when it stands alone.
    async fn fetch_part(&self, http: &reqwest::Client, to: &Path, progress: &Progress, before: u64, whole: u64) -> Result<()> {
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let part = std::path::PathBuf::from(part);
        let res = http.get(self.url).send().await.and_then(|r| r.error_for_status()).context("Download failed")?;
        let total = res.content_length().unwrap_or(self.mb as u64 * 1_000_000).max(1);
        let mut out = tokio::fs::File::create(&part).await?;
        let (mut hash, mut got) = (Sha256::new(), 0u64);
        let mut body = res.bytes_stream();
        while let Some(b) = tokio::time::timeout(Duration::from_secs(60), body.next()).await.context("Download stalled")? {
            let b = b.context("Download interrupted")?;
            hash.update(&b);
            out.write_all(&b).await?;
            got += b.len() as u64;
            let done = if whole > 0 { (before * 1_000_000 + got) * 100 / (whole * 1_000_000) } else { got * 100 / total };
            progress.0.lock().unwrap().0 = Some(done.min(99) as u8);
        }
        out.flush().await?;
        drop(out);
        let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if sum != self.sha {
            tokio::fs::remove_file(&part).await.ok();
            bail!("The {} download was corrupted. Please try again.", self.id);
        }
        tokio::fs::rename(part, to).await?;
        Ok(())
    }
}
