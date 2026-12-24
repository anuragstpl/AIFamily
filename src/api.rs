//! HTTP surface used by the window. Bound to loopback, and closed to other websites.
use crate::store::*;
use crate::{App, chat, llm, persona};
use anyhow::{Context, anyhow};
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Multipart, Path, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

#[derive(rust_embed::Embed)]
#[folder = "web/"]
struct Web;

pub struct Error(StatusCode, anyhow::Error);
impl<E: Into<anyhow::Error>> From<E> for Error {
    fn from(e: E) -> Self {
        Error(StatusCode::BAD_REQUEST, e.into())
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": format!("{:#}", self.1) }))).into_response()
    }
}
fn missing() -> Error {
    Error(StatusCode::NOT_FOUND, anyhow!("That no longer exists."))
}
type Res<T = Json<Value>> = Result<T, Error>;
type S = State<Arc<App>>;

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/state", get(state))
        .route("/api/settings", patch(settings))
        .route("/api/members", post(member_add))
        .route("/api/members/{id}", patch(member_edit).delete(member_delete))
        .route("/api/members/{id}/mind", get(mind))
        .route("/api/members/{id}/learn", post(learn))
        .route("/api/members/{id}/draft", post(draft))
        .route("/api/memories", get(memories_count).delete(memories_clear))
        .route("/api/members/{id}/memories", post(memory_add).delete(memory_clear))
        .route("/api/members/{id}/memories/{mid}", delete(memory_delete))
        .route("/api/members/{id}/sources", post(source_add))
        .route("/api/members/{id}/sources/{sid}", delete(source_delete))
        .route("/api/avatars", post(avatar_add))
        .route("/api/avatars/{id}", patch(avatar_edit).delete(avatar_delete))
        .route("/api/avatars/{id}/face", post(avatar_face))
        .route("/api/providers", post(provider_add))
        .route("/api/providers/{id}", patch(provider_edit).delete(provider_delete))
        .route("/api/providers/{id}/models", get(provider_models))
        .route("/api/messages", get(messages).delete(messages_clear))
        .route("/api/chat", post(say))
        .route("/api/chat/stop", post(stop))
        .route("/api/transcribe", post(transcribe))
        .route("/api/awake", post(awake))
        .route("/api/speechify", get(cloud_voices).post(cloud_connect).delete(cloud_disconnect))
        .route("/api/speak", post(speak))
        .route("/api/members/{id}/voice", post(voice_copy).delete(voice_forget))
        .route("/api/clones", get(clones_status).post(clones_install))
        .route("/api/clones/warm", post(clones_warm))
        .route("/api/people", get(people_status).post(people_install))
        .route("/api/people/face", post(people_face))
        .route("/api/voices", get(voices_status).post(voices_install))
        .route("/api/heads", get(heads_status).post(heads_install))
        .route("/api/whisper", get(whisper_status).post(whisper_install))
        .route("/api/hindi", get(hindi_status).post(hindi_install))
        .route("/media/{file}", get(media))
        .fallback(get(asset))
        .layer(DefaultBodyLimit::max(80 << 20))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// Other sites open in a browser can reach 127.0.0.1 too. Checking Host defeats DNS rebinding,
/// and checking Origin stops them from posting to us.
fn same_site(req: &Request, port: u16) -> bool {
    let h = |n: header::HeaderName| req.headers().get(n).and_then(|v| v.to_str().ok());
    let hosts = [format!("127.0.0.1:{}", port), format!("localhost:{}", port)];
    let host_ok = h(header::HOST).is_some_and(|x| hosts.iter().any(|a| a == x));
    let origin_ok = match h(header::ORIGIN) {
        Some(o) => o.strip_prefix("http://").is_some_and(|o| hosts.iter().any(|a| a == o)),
        None => {
            let site = req.headers().get("sec-fetch-site").and_then(|v| v.to_str().ok());
            req.method() == Method::GET || !matches!(site, Some("cross-site" | "same-site"))
        }
    };
    host_ok && origin_ok
}
async fn guard(State(app): S, req: Request, next: Next) -> Response {
    if !same_site(&req, app.port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    let hs = res.headers_mut();
    hs.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    hs.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    hs.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' blob: data:; connect-src 'self' blob: data:; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    res
}

async fn asset(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match Web::get(path) {
        Some(f) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref()), (header::CACHE_CONTROL, "no-cache")], f.data.into_owned()).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn plain_name(f: &str) -> bool {
    !f.starts_with('.') && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}
async fn media(State(app): S, Path(file): Path<String>) -> Response {
    if !plain_name(&file) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(app.media.join(&file)).await {
        Ok(b) => {
            let mime = mime_guess::from_path(&file).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref()), (header::CACHE_CONTROL, "max-age=31536000, immutable")], b).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn state(State(app): S) -> Res {
    Ok(Json(json!({
        "members": app.store.list::<Member>()?,
        "avatars": app.store.list::<Avatar>()?,
        "providers": app.store.list::<Provider>()?,
        "settings": app.store.settings()?,
        "whisper": app.whisper.status(),
        "hindi": app.hindi.status(),
        "heads": app.heads.status(),
        "voices": app.speech.status(),
        "clones": app.clones.status(),
        "people": app.people.status(),
        "cloud": { "on": app.cloud.on(), "voices": [] },
    })))
}

async fn settings(State(app): S, Json(p): Json<Value>) -> Res<Json<Settings>> {
    let mut v = serde_json::to_value(app.store.settings()?)?;
    if let (Some(v), Some(p)) = (v.as_object_mut(), p.as_object()) {
        v.extend(p.clone());
    }
    let s: Settings = serde_json::from_value(v)?;
    app.store.save_settings(&s)?;
    Ok(Json(s))
}

// ---- members
fn check(m: &Member) -> anyhow::Result<()> {
    anyhow::ensure!(!m.name.trim().is_empty(), "Give this person a name.");
    anyhow::ensure!(!m.relationship.trim().is_empty(), "Choose who this person is to you.");
    Ok(())
}
async fn member_add(State(app): S, Json(mut m): Json<Member>) -> Res<Json<Member>> {
    m.voiceprint = None;
    check(&m)?;
    Ok(Json(app.store.insert(m)?))
}
async fn member_edit(State(app): S, Path(id): Path<i64>, Json(mut p): Json<Value>) -> Res<Json<Member>> {
    // File names are chosen by us alone.
    p.as_object_mut().map(|p| p.remove("voiceprint"));
    let mut m = serde_json::to_value(app.store.get::<Member>(id)?.ok_or_else(missing)?)?;
    if let (Some(m), Some(p)) = (m.as_object_mut(), p.as_object()) {
        m.extend(p.clone());
    }
    check(&serde_json::from_value(m)?)?;
    Ok(Json(app.store.patch(id, &p)?.ok_or_else(missing)?))
}
async fn member_delete(State(app): S, Path(id): Path<i64>) -> Res {
    let print = app.store.get::<Member>(id)?.and_then(|m| m.voiceprint);
    drop_print(&app, print).await;
    app.store.delete_member(id)?;
    Ok(Json(json!({})))
}
fn member(app: &App, id: i64) -> Result<Member, Error> {
    app.store.get(id)?.ok_or_else(missing)
}
async fn mind(State(app): S, Path(id): Path<i64>) -> Res {
    Ok(Json(json!({ "memories": app.store.memories(id)?, "sources": app.store.sources(id)? })))
}
async fn learn(State(app): S, Path(id): Path<i64>) -> Res {
    let m = member(&app, id)?;
    let _busy = app.learning.lock().await;
    Ok(Json(json!({ "added": chat::learn(&app, &m, 1).await? })))
}
async fn draft(State(app): S, Path(id): Path<i64>) -> Res {
    Ok(Json(chat::draft_persona(&app, &member(&app, id)?).await?))
}
#[derive(Deserialize)]
struct Text {
    text: String,
}
async fn memory_add(State(app): S, Path(id): Path<i64>, Json(t): Json<Text>) -> Res {
    member(&app, id)?;
    let t = t.text.trim();
    if t.is_empty() {
        return Err(anyhow!("Write something to remember.").into());
    }
    app.store.add_memory(id, t, 5)?;
    Ok(Json(json!({})))
}
/// How much each person remembers, for the warning shown before clearing it.
async fn memories_count(State(app): S) -> Res {
    let mut v = vec![];
    for m in app.store.list::<Member>()? {
        v.push(json!({ "name": m.name, "count": app.store.memories(m.id)?.len() }));
    }
    Ok(Json(json!(v)))
}
/// The whole family forgets. Anyone still talking stops first, so that nothing old slips back in.
async fn memories_clear(State(app): S) -> Res {
    app.floor.send_replace_with();
    let mut removed = 0;
    for m in app.store.list::<Member>()? {
        removed += app.store.forget_all(m.id)?;
    }
    Ok(Json(json!({ "removed": removed })))
}
async fn memory_clear(State(app): S, Path(id): Path<i64>) -> Res {
    member(&app, id)?;
    Ok(Json(json!({ "removed": app.store.forget_all(id)? })))
}
async fn memory_delete(State(app): S, Path((id, mid)): Path<(i64, i64)>) -> Res {
    app.store.delete_memory(id, mid)?;
    Ok(Json(json!({})))
}

/// Accepts a `file`, or a `url`, or pasted `text`.
async fn source_add(State(app): S, Path(id): Path<i64>, mut form: Multipart) -> Res<Json<Source>> {
    member(&app, id)?;
    let f = form.next_field().await?.context("Nothing was sent.")?;
    let (title, kind, text) = match f.name().unwrap_or("") {
        "file" => {
            let name = f.file_name().unwrap_or("file.txt").to_string();
            let bytes = f.bytes().await?;
            let n = name.clone();
            let text = tokio::task::spawn_blocking(move || persona::extract(&n, &bytes))
                .await
                .map_err(|_| anyhow!("{name} could not be read."))??;
            (name, "file", text)
        }
        "url" => {
            let url = f.text().await?.trim().to_string();
            let text = fetch_page(&app.http, &url).await?;
            (url, "link", text)
        }
        _ => {
            let t = f.text().await?;
            (t.trim().chars().take(48).collect(), "note", t)
        }
    };
    let chunks = persona::chunk(&text);
    if chunks.is_empty() {
        return Err(anyhow!("There is no text in there to learn from.").into());
    }
    if chunks.len() > 20_000 {
        return Err(anyhow!("That is too long. Split it into smaller files.").into());
    }
    Ok(Json(app.store.add_source(id, &title, kind, &chunks)?))
}
async fn fetch_page(http: &reqwest::Client, url: &str) -> anyhow::Result<String> {
    anyhow::ensure!(url.starts_with("https://") || url.starts_with("http://"), "Enter a full web address starting with https://");
    let res = http.get(url).timeout(Duration::from_secs(30)).send().await.and_then(|r| r.error_for_status()).context("Couldn't open that page")?;
    let kind = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mut body = vec![];
    let mut s = res.bytes_stream();
    while let Some(b) = s.next().await {
        body.extend_from_slice(&b?);
        anyhow::ensure!(body.len() < 8 << 20, "That page is too large.");
    }
    let name = if kind.contains("pdf") { "p.pdf" } else if kind.contains("html") { "p.html" } else if kind.starts_with("text/") || kind.contains("json") { "p.txt" } else { "p.unsupported" };
    tokio::task::spawn_blocking(move || persona::extract(name, &body)).await.map_err(|_| anyhow!("That page could not be read."))?
}
async fn source_delete(State(app): S, Path((id, sid)): Path<(i64, i64)>) -> Res {
    app.store.delete_source(id, sid)?;
    Ok(Json(json!({})))
}

// ---- avatars
async fn avatar_add(State(app): S, mut form: Multipart) -> Res<Json<Avatar>> {
    let mut a: Option<Avatar> = None;
    let (mut photo, mut model, mut source) = (None, None, None);
    while let Some(f) = form.next_field().await? {
        match f.name().unwrap_or("") {
            "avatar" => a = Some(serde_json::from_str(&f.text().await?)?),
            "photo" => {
                let b = f.bytes().await?;
                let ext = if b.starts_with(&[0xFF, 0xD8]) { "jpg" } else if b.starts_with(b"\x89PNG") { "png" } else { return Err(anyhow!("Use a JPEG or PNG photo.").into()) };
                photo = Some((ext, b));
            }
            "source" => {
                let b = f.bytes().await?;
                if b.len() != crate::sculpt::INPUT {
                    return Err(anyhow!("The prepared photo is incomplete.").into());
                }
                source = Some(("face", b));
            }
            "model" => {
                let b = f.bytes().await?;
                if !b.starts_with(b"glTF") {
                    return Err(anyhow!("3D models must be binary glTF (.glb) files.").into());
                }
                model = Some(("glb", b));
            }
            _ => {}
        }
    }
    let mut a = a.context("Avatar details are missing.")?;
    let put = |f: Option<(&'static str, Bytes)>| {
        let dir = app.media.clone();
        async move {
            let Some((ext, b)) = f else { return anyhow::Ok(None) };
            let name = format!("{:032x}.{ext}", rand::random::<u128>());
            tokio::fs::write(dir.join(&name), b).await?;
            Ok(Some(name))
        }
    };
    a.photo = put(photo).await?;
    a.model = put(model).await?;
    a.source = put(source).await?;
    a.error = None;
    a.face = None;
    let a = app.store.insert(a)?;
    app.heads.wake();
    Ok(Json(a))
}
async fn avatar_edit(State(app): S, Path(id): Path<i64>, Json(p): Json<Value>) -> Res<Json<Avatar>> {
    // File names are chosen by us alone.
    let safe: serde_json::Map<_, _> = p.as_object().into_iter().flatten().filter(|(k, _)| *k == "name" || *k == "spec").map(|(k, v)| (k.clone(), v.clone())).collect();
    Ok(Json(app.store.patch(id, &Value::Object(safe))?.ok_or_else(missing)?))
}
async fn avatar_face(State(app): S, Path(id): Path<i64>, mut form: Multipart) -> Res<Json<Avatar>> {
    let old: Avatar = app.store.get(id)?.ok_or_else(missing)?;
    let f = form.next_field().await?.context("The picture is missing.")?;
    let b = f.bytes().await?;
    if !b.starts_with(&[0xFF, 0xD8]) {
        return Err(anyhow!("The picture must be a JPEG.").into());
    }
    let name = format!("{:032x}.jpg", rand::random::<u128>());
    tokio::fs::write(app.media.join(&name), b).await?;
    let new = app.store.patch::<Avatar>(id, &json!({ "face": name }))?;
    // Deleted in the meantime, or replaced: one of the two files has no owner now.
    let stale = if new.is_some() { old.face } else { Some(name) };
    if let Some(f) = stale.filter(|f| plain_name(f)) {
        tokio::fs::remove_file(app.media.join(f)).await.ok();
    }
    Ok(Json(new.ok_or_else(missing)?))
}
async fn avatar_delete(State(app): S, Path(id): Path<i64>) -> Res {
    let a: Avatar = app.store.get(id)?.ok_or_else(missing)?;
    for m in app.store.list::<Member>()?.iter().filter(|m| m.avatar_id == Some(id)) {
        app.store.patch::<Member>(m.id, &json!({ "avatar_id": null }))?;
    }
    app.store.delete::<Avatar>(id)?;
    for f in [a.photo, a.model, a.face, a.source].into_iter().flatten().filter(|f| plain_name(f)) {
        tokio::fs::remove_file(app.media.join(f)).await.ok();
    }
    Ok(Json(json!({})))
}

// ---- providers
#[derive(Deserialize)]
struct ProviderForm {
    name: String,
    kind: ProviderKind,
    base_url: String,
    /// Absent keeps the stored key.
    key: Option<String>,
}
fn check_url(u: &str) -> anyhow::Result<String> {
    let u = u.trim().trim_end_matches('/');
    anyhow::ensure!(u.starts_with("http://") || u.starts_with("https://"), "The address must start with http:// or https://");
    Ok(u.into())
}
async fn provider_add(State(app): S, Json(f): Json<ProviderForm>) -> Res<Json<Provider>> {
    let mut p = app.store.insert(Provider { id: 0, name: f.name, kind: f.kind, base_url: check_url(&f.base_url)?, has_key: false })?;
    if let Some(k) = f.key.filter(|k| !k.trim().is_empty()) {
        if let Err(e) = llm::save_key(p.id, k.trim()) {
            app.store.delete::<Provider>(p.id)?;
            return Err(e.into());
        }
        p = app.store.patch(p.id, &json!({ "has_key": true }))?.ok_or_else(missing)?;
    }
    let s = app.store.settings()?;
    if s.default_provider.is_none() {
        app.store.save_settings(&Settings { default_provider: Some(p.id), default_model: String::new(), ..s })?;
    }
    Ok(Json(p))
}
async fn provider_edit(State(app): S, Path(id): Path<i64>, Json(f): Json<ProviderForm>) -> Res<Json<Provider>> {
    let old: Provider = app.store.get(id)?.ok_or_else(missing)?;
    let base = check_url(&f.base_url)?;
    let has_key = match f.key.as_deref().map(str::trim) {
        Some(k) if !k.is_empty() => {
            llm::save_key(id, k)?;
            true
        }
        // Never send a stored key to an address it wasn't entered for.
        _ if old.has_key && old.base_url != base => {
            return Err(anyhow!("The address changed, so please enter the API key again.").into());
        }
        _ => old.has_key,
    };
    let p = json!({ "name": f.name, "kind": f.kind, "base_url": base, "has_key": has_key });
    Ok(Json(app.store.patch(id, &p)?.ok_or_else(missing)?))
}
async fn provider_delete(State(app): S, Path(id): Path<i64>) -> Res {
    app.store.delete::<Provider>(id)?;
    llm::delete_key(id);
    for m in app.store.list::<Member>()?.iter().filter(|m| m.provider_id == Some(id)) {
        app.store.patch::<Member>(m.id, &json!({ "provider_id": null, "model": "" }))?;
    }
    let s = app.store.settings()?;
    if s.default_provider == Some(id) {
        app.store.save_settings(&Settings { default_provider: None, default_model: String::new(), ..s })?;
    }
    Ok(Json(json!({})))
}
async fn provider_models(State(app): S, Path(id): Path<i64>) -> Res {
    let p = app.store.get(id)?.ok_or_else(missing)?;
    Ok(Json(json!(llm::models(&app.http, &p).await?)))
}

// ---- conversation
async fn messages(State(app): S) -> Res {
    Ok(Json(json!(app.store.messages(None, 0, 200)?)))
}
async fn messages_clear(State(app): S) -> Res {
    app.floor.send_replace_with();
    app.store.clear_messages()?;
    Ok(Json(json!({})))
}
#[derive(Deserialize)]
struct Say {
    text: String,
    #[serde(default)]
    target: Option<i64>,
    /// Only this group is in the room; everyone when missing.
    #[serde(default)]
    circle: Option<String>,
    #[serde(default)]
    local_time: String,
}
async fn say(State(app): S, Json(q): Json<Say>) -> Res<Response> {
    let text = q.text.trim().to_string();
    if text.is_empty() {
        return Err(anyhow!("Say something first.").into());
    }
    app.touch();
    let events = chat::turn(app, text, q.target, q.circle, q.local_time.chars().take(80).collect())
        .map(|e| serde_json::to_string(&e).map(|s| s + "\n"));
    Ok(([(header::CONTENT_TYPE, "application/x-ndjson")], Body::from_stream(events)).into_response())
}
async fn stop(State(app): S) -> Res {
    app.floor.send_replace_with();
    Ok(Json(json!({})))
}

// ---- speech
/// The microphone was switched on: get ready, and leave the computer free.
async fn awake(State(app): S) -> Res {
    app.touch();
    let s = app.store.settings()?;
    if s.spoken.iter().any(|l| l == "hi") {
        app.hindi.warm();
    }
    let id = s.whisper_model;
    tokio::spawn(async move { app.whisper.warm(&id).await });
    Ok(Json(json!({})))
}
async fn transcribe(State(app): S, wav: Bytes) -> Res {
    if !wav.starts_with(b"RIFF") {
        return Err(anyhow!("Expected WAV audio.").into());
    }
    let s = app.store.settings()?;
    app.touch();
    // What the user speaks, not what the others answer in: Hindi forced through English comes out as nonsense.
    let langs: Vec<&str> = if s.spoken.is_empty() { vec!["en", "hi"] } else { s.spoken.iter().map(String::as_str).collect() };
    let lang = app.whisper.language(&wav, &s.whisper_model, &langs).await?;
    if lang == "hi" && app.hindi.installed() {
        let text = app.hindi.hear(wav.to_vec()).await?;
        app.touch();
        return Ok(Json(json!({ "text": text, "language": lang })));
    }
    let names: Vec<String> = app.store.list::<Member>()?.into_iter().flat_map(|m| std::iter::once(m.name).chain(m.nicknames)).collect();
    let hint = if names.is_empty() { String::new() } else { format!("{}.", names.join(", ")) };
    let text = app.whisper.transcribe(wav.to_vec(), &s.whisper_model, lang, &hint).await?;
    app.touch();
    // On near-silence whisper can echo the hint back.
    let echo = !hint.is_empty() && text.trim_end_matches('.') == hint.trim_end_matches('.') && names.len() > 1;
    Ok(Json(json!({ "text": if echo { "" } else { &text }, "language": lang })))
}
#[derive(Deserialize)]
struct Line {
    text: String,
    language: String,
    voice: i32,
    #[serde(default = "normal")]
    speed: f32,
    /// Whose copied voice to use, if they have one.
    #[serde(default)]
    member: Option<i64>,
    /// A Speechify voice. The local one steps in when it fails.
    #[serde(default)]
    cloud: Option<String>,
}
fn normal() -> f32 {
    1.0
}
async fn cloud_voices(State(app): S) -> Res {
    Ok(Json(json!({ "on": app.cloud.on(), "voices": app.cloud.voices().await? })))
}
#[derive(Deserialize)]
struct Key {
    key: String,
}
async fn cloud_connect(State(app): S, Json(k): Json<Key>) -> Res {
    app.cloud.connect(&k.key).await?;
    cloud_voices(State(app)).await
}
async fn cloud_disconnect(State(app): S) -> Res {
    app.cloud.disconnect().await;
    Ok(Json(json!({ "on": false, "voices": [] })))
}
async fn speak(State(app): S, Json(l): Json<Line>) -> Res<Response> {
    app.touch();
    let mut note = None;
    if let Some(voice) = &l.cloud {
        match app.cloud.say(&l.text, &l.language, voice, l.speed).await {
            Ok((sound, rate)) => {
                app.touch();
                return Ok(([(header::CONTENT_TYPE, "audio/wav")], crate::speech::wav(&sound, rate)).into_response());
            }
            Err(e) => note = Some(e),
        }
    }
    let made = speak_here(&app, l).await;
    app.touch();
    match (made, note) {
        (Ok(wav), None) => Ok(([(header::CONTENT_TYPE, "audio/wav")], wav).into_response()),
        (Ok(wav), Some(e)) => {
            let why: String = format!("{e}").chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).take(200).collect();
            Ok(([(header::CONTENT_TYPE, "audio/wav".to_string()), (header::HeaderName::from_static("x-note"), why)], wav).into_response())
        }
        // What went wrong first is what the user can fix.
        (Err(e), first) => Err(first.unwrap_or(e).into()),
    }
}
async fn speak_here(app: &App, l: Line) -> anyhow::Result<Vec<u8>> {
    let copied = match l.member {
        Some(id) if app.clones.installed() => app.store.get::<Member>(id)?.and_then(|m| m.voiceprint),
        _ => None,
    };
    let base = copied.as_ref().map_or(l.voice, |v| v.base);
    let (mut sound, mut rate) = app.speech.say(l.text, &l.language, base, l.speed).await?;
    if let Some(v) = copied {
        (sound, rate) = app.clones.wear(app.media.join(v.file), sound, rate).await?;
    }
    Ok(crate::speech::wav(&sound, rate))
}
/// Takes a cleaned-up recording: 24 kHz mono, 32-bit little-endian floats. Only the print made from it is kept.
async fn voice_copy(State(app): S, Path(id): Path<i64>, body: Bytes) -> Res<Json<Member>> {
    let old = member(&app, id)?.voiceprint;
    if body.len() % 4 != 0 {
        return Err(anyhow!("That recording is incomplete.").into());
    }
    let sound = body.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let (print, base) = app.clones.study(sound).await?;
    let file = format!("{:032x}.voice", rand::random::<u128>());
    tokio::fs::write(app.media.join(&file), print).await?;
    let m = app.store.patch(id, &json!({ "voiceprint": Voiceprint { file, base } }))?.ok_or_else(missing)?;
    drop_print(&app, old).await;
    Ok(Json(m))
}
async fn voice_forget(State(app): S, Path(id): Path<i64>) -> Res<Json<Member>> {
    let old = member(&app, id)?.voiceprint;
    let m = app.store.patch(id, &json!({ "voiceprint": null }))?.ok_or_else(missing)?;
    drop_print(&app, old).await;
    Ok(Json(m))
}
async fn drop_print(app: &App, v: Option<Voiceprint>) {
    if let Some(v) = v.filter(|v| plain_name(&v.file)) {
        tokio::fs::remove_file(app.media.join(v.file)).await.ok();
    }
}
async fn clones_status(State(app): S) -> Res {
    Ok(Json(app.clones.status()))
}
/// The recording panel is open, so the models are about to be needed.
async fn clones_warm(State(app): S) {
    app.clones.warm();
}
async fn clones_install(State(app): S) -> Res {
    if app.clones.progress.begin() {
        let a = app.clone();
        tokio::spawn(async move { a.clones.install().await });
    }
    Ok(Json(app.clones.status()))
}
async fn people_status(State(app): S) -> Res {
    Ok(Json(app.people.status()))
}
async fn people_install(State(app): S) -> Res {
    if app.people.progress.begin() {
        let a = app.clone();
        tokio::spawn(async move { a.people.install().await });
    }
    Ok(Json(app.people.status()))
}
async fn people_face(State(app): S, Json(who): Json<crate::people::Who>) -> Res<Response> {
    Ok(([(header::CONTENT_TYPE, "image/png")], app.people.face(&who).await?).into_response())
}
async fn voices_status(State(app): S) -> Res {
    Ok(Json(app.speech.status()))
}
async fn voices_install(State(app): S) -> Res {
    if app.speech.progress.begin() {
        let a = app.clone();
        tokio::spawn(async move { a.speech.install().await });
    }
    Ok(Json(app.speech.status()))
}
/// Avatars are included because their pictures change as heads are finished.
async fn heads_status(State(app): S) -> Res {
    Ok(Json(json!({ "heads": app.heads.status(), "avatars": app.store.list::<Avatar>()? })))
}
async fn heads_install(State(app): S) -> Res {
    if app.heads.progress.begin() {
        let a = app.clone();
        tokio::spawn(async move { a.heads.install().await });
    }
    Ok(Json(app.heads.status()))
}
async fn whisper_status(State(app): S) -> Res {
    Ok(Json(json!(app.whisper.status())))
}
async fn hindi_status(State(app): S) -> Res {
    Ok(Json(app.hindi.status()))
}
async fn hindi_install(State(app): S) -> Res {
    if app.hindi.progress.begin() {
        let a = app.clone();
        tokio::spawn(async move { a.hindi.install().await });
    }
    Ok(Json(app.hindi.status()))
}
#[derive(Deserialize)]
struct Install {
    model: String,
}
async fn whisper_install(State(app): S, Json(q): Json<Install>) -> Res {
    if app.whisper.progress.begin() {
        let a = app.clone();
        tokio::spawn(async move { a.whisper.install(q.model).await });
    }
    Ok(Json(json!(app.whisper.status())))
}
