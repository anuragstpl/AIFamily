//! Voices from Speechify's online service. They answer faster than voices made on this computer, but the words
//! being spoken are sent to Speechify.
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::{Mutex, Semaphore};

pub const HOME: &str = "https://api.speechify.ai";
const RATE: u32 = 24000;

#[derive(Clone, Debug, Serialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
    pub gender: String,
    pub locale: String,
    /// Speechify's own favourites come first.
    pub rank: i64,
    /// Works with the quicker, cheaper English model.
    pub english: bool,
}

pub struct Speechify {
    http: reqwest::Client,
    base: String,
    key: std::sync::Mutex<Option<String>>,
    voices: Mutex<Vec<Voice>>,
    /// The free plan allows three requests at a time.
    slots: Semaphore,
}

fn vault() -> Result<keyring::Entry> {
    Ok(keyring::Entry::new("AIFamily", "speechify")?)
}

impl Speechify {
    pub fn new(base: &str, http: reqwest::Client) -> Self {
        let key = if cfg!(test) { None } else { vault().and_then(|e| Ok(e.get_password()?)).ok() };
        Self { http, base: base.into(), key: key.into(), voices: Mutex::default(), slots: Semaphore::new(2) }
    }
    fn key(&self) -> Option<String> {
        self.key.lock().unwrap().clone()
    }
    pub fn on(&self) -> bool {
        self.key().is_some()
    }
    /// Keeps the key in Windows Credential Manager once Speechify has accepted it.
    pub async fn connect(&self, key: &str) -> Result<()> {
        let key = key.trim();
        ensure!(!key.is_empty() && key.is_ascii() && !key.contains(char::is_whitespace), "Paste the whole API key.");
        let found = self.list(key).await?;
        if !cfg!(test) {
            vault()?.set_password(key).context("saving the key in Windows Credential Manager")?;
        }
        *self.voices.lock().await = found;
        *self.key.lock().unwrap() = Some(key.into());
        Ok(())
    }
    pub async fn disconnect(&self) {
        if !cfg!(test) {
            let _ = vault().map(|e| e.delete_credential());
        }
        *self.key.lock().unwrap() = None;
        self.voices.lock().await.clear();
    }
    pub async fn voices(&self) -> Result<Vec<Voice>> {
        let Some(key) = self.key() else { return Ok(vec![]) };
        let mut v = self.voices.lock().await;
        if v.is_empty() {
            *v = self.list(&key).await?;
        }
        Ok(v.clone())
    }
    async fn list(&self, key: &str) -> Result<Vec<Voice>> {
        let (mut out, mut cursor) = (vec![], None::<String>);
        for _ in 0..20 {
            let mut q = vec![("limit", "200".to_string()), ("model", "simba-3.5".into())];
            q.extend(cursor.take().map(|c| ("cursor", c)));
            let r = self.http.get(format!("{}/v1/voices", self.base)).query(&q).timeout(Duration::from_secs(20));
            let page: Value = self.send(r, key).await?.json().await.context("Speechify's list of voices could not be read.")?;
            let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
            out.extend(page["voices"].as_array().into_iter().flatten().map(|v| Voice {
                id: s(v, "id"),
                name: s(v, "display_name"),
                gender: s(v, "gender"),
                locale: s(v, "locale"),
                rank: v["staff_pick_rank"].as_i64().unwrap_or(999),
                english: v["models"].as_array().is_some_and(|m| m.iter().any(|m| m["name"] == "simba-3.2")),
            }));
            cursor = page["next_cursor"].as_str().map(String::from).filter(|_| page["has_more"] == true);
            if cursor.is_none() {
                break;
            }
        }
        out.sort_by_key(|v| v.rank);
        Ok(out)
    }
    async fn send(&self, r: reqwest::RequestBuilder, key: &str) -> Result<reqwest::Response> {
        let r = r.bearer_auth(key).header("Speechify-Version", "2026-09-30");
        for go in 0.. {
            let res = r.try_clone().context("request")?.send().await.map_err(|_| anyhow!("Speechify could not be reached. Check the internet connection."))?;
            let status = res.status().as_u16();
            let wait = res.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok()).unwrap_or(1);
            if res.status().is_success() {
                return Ok(res);
            }
            if status == 429 && go < 3 && wait <= 4 {
                tokio::time::sleep(Duration::from_secs(wait.max(1))).await;
                continue;
            }
            let body: Value = res.json().await.unwrap_or_default();
            match status {
                401 => bail!("Speechify did not accept the key. Check it in Settings."),
                402 => bail!("The Speechify allowance is used up for this month."),
                429 => bail!("Speechify is getting too many requests. Try again in a moment."),
                _ => bail!("Speechify answered {status}: {}", body["error"]["message"].as_str().unwrap_or("no reason given")),
            }
        }
        unreachable!()
    }
    /// Speaks one short text; returns the samples and their rate.
    pub async fn say(&self, text: &str, language: &str, voice: &str, speed: f32) -> Result<(Vec<f32>, u32)> {
        let key = self.key().context("Add your Speechify key in Settings.")?;
        ensure!(text.chars().count() <= 2000, "That is too long to say at once.");
        let english = language == "en" && self.voices().await?.iter().any(|v| v.id == voice && v.english && v.locale.starts_with("en"));
        let input = if (speed - 1.0).abs() < 0.03 {
            text.replace('<', " ")
        } else {
            let t = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            format!("<speak><prosody rate=\"{:+.0}%\">{t}</prosody></speak>", (speed.clamp(0.5, 2.0) - 1.0) * 100.0)
        };
        let body = json!({
            "input": input, "voice_id": voice, "language": language, "output_format": format!("pcm_{RATE}"),
            "model": if english { "simba-3.2" } else { "simba-3.5" },
        });
        let _slot = self.slots.acquire().await?;
        let r = self.http.post(format!("{}/v1/audio/stream", self.base)).json(&body).timeout(Duration::from_secs(25));
        let sound = self.send(r, &key).await?.bytes().await.context("Speechify stopped in the middle of a sentence.")?;
        ensure!(sound.len() > 1000, "Speechify sent no sound.");
        Ok((sound.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect(), RATE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, body::Bytes, extract::Query, http::HeaderMap, http::StatusCode, response::IntoResponse, routing};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    /// Behaves like the service as its documentation describes it.
    async fn service() -> String {
        static CALLS: AtomicU32 = AtomicU32::new(0);
        let voices = |h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
            if h["authorization"] != "Bearer good" {
                return (StatusCode::UNAUTHORIZED, Json(json!({ "error": { "code": "unauthorized", "message": "no" } })));
            }
            let v = |id: &str, l: &str, m: &str| json!({ "id": id, "display_name": id, "gender": "female", "locale": l, "models": [{ "name": m, "languages": [] }], "type": "shared" });
            Json(match q.get("cursor") {
                None => json!({ "voices": [v("mihika", "hi-IN", "simba-3.5")], "has_more": true, "next_cursor": "a&b" }),
                Some(c) => {
                    assert_eq!(c, "a&b");
                    json!({ "voices": [v("geffen_32", "en-US", "simba-3.2")], "has_more": false, "next_cursor": null })
                }
            })
            .into_parts_ok()
        };
        let stream = |b: Bytes| async move {
            let q: Value = serde_json::from_slice(&b).unwrap();
            assert_eq!(q["output_format"], "pcm_24000");
            match q["input"].as_str().unwrap() {
                "used up" => (StatusCode::PAYMENT_REQUIRED, "{}").into_response(),
                "busy" if CALLS.fetch_add(1, Relaxed) == 0 => (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")], "{}").into_response(),
                t => {
                    assert_eq!(q["model"], if q["voice_id"] == "geffen_32" && q["language"] == "en" { "simba-3.2" } else { "simba-3.5" });
                    assert!(!t.starts_with("<speak>") || t.contains("rate=\"+20%\"") && t.contains("Tom &amp; Meera"), "{t}");
                    16384i16.to_le_bytes().repeat(1000).into_response()
                }
            }
        };
        let s = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", s.local_addr().unwrap());
        let r = Router::new().route("/v1/voices", routing::get(voices)).route("/v1/audio/stream", routing::post(stream));
        tokio::spawn(async move { axum::serve(s, r).await });
        at
    }
    trait Ok200: Sized {
        fn into_parts_ok(self) -> (StatusCode, Self) {
            (StatusCode::OK, self)
        }
    }
    impl Ok200 for Json<Value> {}

    #[tokio::test]
    async fn speaks_through_the_service() {
        let c = Speechify::new(&service().await, Default::default());
        assert!(!c.on() && c.say("hi", "hi", "mihika", 1.0).await.is_err());
        assert!(c.connect("bad").await.unwrap_err().to_string().contains("did not accept"));
        assert!(!c.on(), "a refused key is not kept");
        c.connect(" good ").await.unwrap();
        assert_eq!(c.voices().await.unwrap().iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["mihika", "geffen_32"]);
        for (text, lang, voice, speed) in [("hello", "en", "geffen_32", 1.0), ("नमस्ते", "hi", "mihika", 1.0), ("Tom & Meera", "en", "mihika", 1.2), ("busy", "hi", "mihika", 1.0)] {
            let (sound, rate) = c.say(text, lang, voice, speed).await.unwrap();
            assert_eq!((sound.len(), sound[0], rate), (1000, 0.5, 24000));
        }
        assert!(c.say("used up", "hi", "mihika", 1.0).await.unwrap_err().to_string().contains("used up"));
        c.disconnect().await;
        assert!(!c.on());
    }
}
