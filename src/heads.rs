//! Turns saved photos into 3D heads in the background, one at a time. The queue is the avatar library
//! itself: an avatar with a `source` but no `model` is waiting, which also survives a restart.
use crate::App;
use crate::download::{File, Progress};
use crate::sculpt;
use crate::store::Avatar;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

const MODEL: File = File {
    id: "avatar",
    file: "lam-20k.safetensors",
    url: "https://huggingface.co/3DAIGC/LAM-20K/resolve/f489b1a8cc06ad48e9833c0324f3f4708c38dbd5/model.safetensors",
    sha: "f527e6e78fd9743aad95cb15b221b864d8b6d356c1d174c0ffad5d74b9a95925",
    mb: 2357,
};

pub struct Heads {
    dir: PathBuf,
    http: reqwest::Client,
    pub progress: Progress,
    kick: Notify,
    now: AtomicI64,
    percent: AtomicU32,
    /// Only the test suite replaces the real thing.
    pub make: Mutex<fn(&std::path::Path, &[u8], &(dyn Fn(f32) + Sync)) -> Result<Vec<u8>>>,
}

pub fn waiting(a: &Avatar) -> bool {
    a.source.is_some() && a.model.is_none() && a.error.is_none()
}

impl Heads {
    pub fn new(dir: PathBuf, http: reqwest::Client) -> Self {
        Self {
            dir,
            http,
            progress: Progress::default(),
            kick: Notify::new(),
            now: AtomicI64::new(0),
            percent: AtomicU32::new(0),
            make: Mutex::new(sculpt::sculpt),
        }
    }
    pub fn path(&self) -> PathBuf {
        self.dir.join(MODEL.file)
    }
    pub fn status(&self) -> Value {
        let (progress, error) = self.progress.get();
        let now = self.now.load(Relaxed);
        json!({
            "installed": self.path().is_file(), "mb": MODEL.mb, "progress": progress, "error": error,
            "making": (now != 0).then_some(now), "percent": self.percent.load(Relaxed),
        })
    }
    pub async fn install(&self) {
        let r = async {
            tokio::fs::create_dir_all(&self.dir).await?;
            if !self.path().is_file() {
                MODEL.fetch(&self.http, &self.path(), &self.progress).await?;
            }
            anyhow::Ok(())
        };
        self.progress.end(r.await);
        self.wake();
    }
    /// Look at the queue again.
    pub fn wake(&self) {
        self.kick.notify_one();
    }
}

/// Runs for as long as the app does.
pub async fn work(app: Arc<App>) {
    loop {
        let next = app.store.list::<Avatar>().unwrap_or_default().into_iter().find(waiting);
        let Some(a) = next.filter(|_| app.heads.path().is_file()) else {
            app.heads.kick.notified().await;
            continue;
        };
        if app.busy() {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            continue;
        }
        app.heads.percent.store(0, Relaxed);
        app.heads.now.store(a.id, Relaxed);
        let done = match build(&app, &a).await {
            Ok(file) => json!({ "model": file, "source": null }),
            Err(e) => {
                tracing::warn!("avatar {}: {e:#}", a.id);
                json!({ "error": format!("{e:#}") })
            }
        };
        let made = done["model"].as_str().map(|f| app.media.join(f));
        match app.store.patch::<Avatar>(a.id, &done) {
            // Deleted while it was being made: nobody needs the result.
            Ok(None) => {
                if let Some(f) = made {
                    tokio::fs::remove_file(f).await.ok();
                }
            }
            Ok(Some(_)) if made.is_some() => {
                if let Some(s) = &a.source {
                    tokio::fs::remove_file(app.media.join(s)).await.ok();
                }
            }
            Ok(_) => {}
            // Without a working database the same avatar would be picked for ever.
            Err(e) => {
                tracing::error!("avatar {}: {e:#}", a.id);
                app.heads.now.store(0, Relaxed);
                app.heads.kick.notified().await;
            }
        }
        app.heads.now.store(0, Relaxed);
    }
}

async fn build(app: &Arc<App>, a: &Avatar) -> Result<String> {
    let input = tokio::fs::read(app.media.join(a.source.as_deref().unwrap_or(""))).await.context("The prepared photo is gone")?;
    let (me, make) = (app.clone(), *app.heads.make.lock().unwrap());
    let head = tokio::task::spawn_blocking(move || make(&me.heads.path(), &input, &|p| {
        me.heads.percent.fetch_max((p * 100.0) as u32, Relaxed);
        // A head in the making pauses while the user talks or waits for a face.
        while me.busy() {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }))
    .await
    .context("The avatar builder stopped unexpectedly")??;
    let name = format!("{:032x}.head", rand::random::<u128>());
    tokio::fs::write(app.media.join(&name), head).await?;
    Ok(name)
}
