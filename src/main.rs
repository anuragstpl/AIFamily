#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod api;
mod chat;
mod clone;
mod director;
mod download;
mod heads;
mod llm;
mod names;
mod people;
mod persona;
mod sculpt;
mod speech;
mod speechify;
mod store;
#[cfg(test)]
mod tests;
mod hindi;
mod whisper;

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, watch};

/// Whose turn it is. Every new turn bumps the number, which makes older ones fall silent.
pub struct Floor(pub watch::Sender<u64>);
impl Floor {
    fn send_replace_with(&self) -> u64 {
        let mut n = 0;
        self.0.send_modify(|v| {
            *v += 1;
            n = *v;
        });
        n
    }
}

pub struct App {
    pub store: store::Store,
    pub http: reqwest::Client,
    pub whisper: whisper::Whisper,
    pub hindi: hindi::Hindi,
    pub heads: heads::Heads,
    pub speech: speech::Speech,
    pub clones: clone::Clones,
    pub people: people::People,
    pub cloud: speechify::Speechify,
    /// When the user last talked to someone or was answered.
    pub talked: std::sync::Mutex<Option<std::time::Instant>>,
    pub media: PathBuf,
    pub port: u16,
    pub floor: Floor,
    /// Held for the length of a turn, so replies are never interleaved.
    pub speaking: Mutex<()>,
    pub learning: Mutex<()>,
}

impl App {
    pub fn new(store: store::Store, data: PathBuf, port: u16) -> Result<Self> {
        let media = data.join("media");
        std::fs::create_dir_all(&media).with_context(|| format!("creating {}", media.display()))?;
        let http = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(8)).build()?;
        Ok(Self {
            store,
            whisper: whisper::Whisper::new(data.join("whisper"), http.clone()),
            hindi: hindi::Hindi::new(data.join("whisper").join("hindi"), http.clone()),
            heads: heads::Heads::new(data.join("avatars"), http.clone()),
            speech: speech::Speech::new(data.join("voices"), http.clone()),
            clones: clone::Clones::new(data.join("voices").join("copy"), http.clone()),
            people: people::People::new(data.join("people"), http.clone()),
            cloud: speechify::Speechify::new(speechify::HOME, http.clone()),
            talked: Default::default(),
            http,
            media,
            port,
            floor: Floor(watch::channel(0).0),
            speaking: Mutex::new(()),
            learning: Mutex::new(()),
        })
    }
}

impl App {
    pub fn touch(&self) {
        *self.talked.lock().unwrap() = Some(std::time::Instant::now());
    }
    /// Someone is talking or waiting for a face. Making 3D heads needs the whole computer, so it waits.
    pub fn busy(&self) -> bool {
        self.people.drawing() || self.talked.lock().unwrap().is_some_and(|t| t.elapsed().as_secs() < 45)
    }
}

fn data_dir() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("AIFAMILY_DATA") {
        return Ok(d.into());
    }
    Ok(directories::ProjectDirs::from("", "", "AIFamily").context("no home folder")?.data_local_dir().into())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let headless = args.iter().any(|a| a == "--serve");
    let port = args.iter().find_map(|a| a.strip_prefix("--port=")).map(str::parse).transpose()?.unwrap_or(7345u16);

    let data = data_dir()?;
    std::fs::create_dir_all(&data)?;
    let rt = tokio::runtime::Runtime::new()?;
    // The port is part of the page's origin, which is where the microphone permission is remembered.
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", port)))
        .with_context(|| format!("AI Family is already running, or port {port} is in use (try --port=7346)"));
    let listener = match listener {
        Ok(l) => l,
        Err(e) if headless => return Err(e),
        Err(e) => return window(None, &format!("{e:#}")),
    };
    let app = Arc::new(App::new(store::Store::open(&data.join("family.db"))?, data, port)?);
    rt.spawn(heads::work(app.clone()));
    let me = app.clone();
    rt.spawn(async move {
        me.speech.warm();
        if me.store.list::<store::Member>().is_ok_and(|l| l.iter().any(|m| m.voiceprint.is_some())) {
            me.clones.warm();
        }
    });
    let url = format!("http://127.0.0.1:{port}/");
    let server = axum::serve(listener, api::router(app.clone()));
    if headless {
        println!("AI Family is at {url}");
        rt.block_on(async {
            tokio::select! {
                r = server => r,
                r = tokio::signal::ctrl_c() => r,
            }
        })?;
        app.whisper.shutdown();
        return Ok(());
    }
    rt.spawn(async move { server.await });
    window(Some((app, rt)), &url)
}

/// Opens the desktop window on `target`, or an error page when there is no app to show.
fn window(app: Option<(Arc<App>, tokio::runtime::Runtime)>, target: &str) -> Result<()> {
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use wry::{PermissionKind, PermissionResponse, WebContext, WebViewBuilder};

    let event_loop = EventLoop::new();
    let window = tao::window::WindowBuilder::new()
        .with_title("AI Family")
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 820.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(420.0, 560.0))
        .build(&event_loop)?;
    #[cfg(windows)]
    {
        use tao::platform::windows::IconExtWindows;
        window.set_window_icon(tao::window::Icon::from_resource(1, None).ok());
    }
    let mut ctx = WebContext::new(Some(data_dir()?.join("webview")));
    let mut b = WebViewBuilder::new_with_web_context(&mut ctx);
    if app.is_some() {
        let home = target.to_string();
        b = b
            .with_url(target)
            .with_navigation_handler(move |u| u.starts_with(&home))
            // Only our own page can load here, so the microphone is the one thing it may use.
            .with_permission_handler(|k| match k {
                PermissionKind::Microphone => PermissionResponse::Allow,
                _ => PermissionResponse::Deny,
            });
    } else {
        b = b.with_html(format!("<body style='font:16px Segoe UI;padding:3rem'><h2>AI Family couldn't start</h2><p>{target}</p>"));
    }
    let webview = b.build(&window)?;
    event_loop.run(move |event, _, flow| {
        let _keep = (&webview, &window);
        *flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            // The event loop ends the process without running destructors.
            if let Some((app, _)) = &app {
                app.whisper.shutdown();
            }
            // Leaving the usual way would wait, unseen, for a 3D head to be finished. It starts again next time.
            window.set_visible(false);
            std::process::exit(0);
        }
    })
}
