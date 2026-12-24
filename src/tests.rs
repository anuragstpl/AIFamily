//! Whole conversations against a scripted model server.
use crate::director::person;
use crate::store::*;
use crate::{App, api, chat};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Log = Arc<Mutex<Vec<Value>>>;

/// Pretends to be Ollama; `script` turns a request into reply text. "SLOW" makes it stall after the first word.
async fn model(script: fn(&Value) -> String) -> (String, Log) {
    let log: Log = Default::default();
    let l = log.clone();
    let r = Router::new().route(
        "/api/chat",
        post(move |Json(q): Json<Value>| {
            l.lock().unwrap().push(q.clone());
            let text = script(&q);
            async move {
                axum::body::Body::from_stream(async_stream::stream! {
                    for w in text.split_inclusive(' ') {
                        if w.trim() == "SLOW" { tokio::time::sleep(Duration::from_secs(30)).await; }
                        yield Ok::<_, std::io::Error>(format!("{}\n", json!({"message": {"content": w}})));
                    }
                })
            }
        }),
    );
    let s = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", s.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(s, r).await });
    (url, log)
}

struct Home {
    app: Arc<App>,
    url: String,
    http: reqwest::Client,
}
async fn home(llm: &str) -> Home {
    let s = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = s.local_addr().unwrap().port();
    let dir = std::env::temp_dir().join(format!("aifamily-test-{port}-{}", std::process::id()));
    let app = Arc::new(App::new(Store::memory(), dir, port).unwrap());
    let p = app.store.insert(Provider { id: 0, name: "Mock".into(), kind: ProviderKind::Ollama, base_url: llm.into(), has_key: false }).unwrap();
    app.store
        .save_settings(&Settings { user_name: "Sam".into(), default_provider: Some(p.id), default_model: "m".into(), learn: false, ..Default::default() })
        .unwrap();
    let r = api::router(app.clone());
    tokio::spawn(async move { axum::serve(s, r).await });
    Home { app, url: format!("http://127.0.0.1:{port}"), http: reqwest::Client::new() }
}
impl Home {
    fn add(&self, name: &str, rel: &str, talk: f32) -> Member {
        self.app.store.insert(Member { talkativeness: talk, ..person(0, name, rel) }).unwrap()
    }
    async fn say(&self, text: &str) -> Vec<Value> {
        let r = self.http.post(format!("{}/api/chat", self.url)).json(&json!({"text": text})).send().await.unwrap();
        assert!(r.status().is_success());
        r.text().await.unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
}
fn spoken(ev: &[Value]) -> Vec<(i64, String)> {
    ev.iter()
        .filter(|e| e["type"] == "end" && !e["message"].is_null())
        .map(|e| (e["member"].as_i64().unwrap(), e["message"]["text"].as_str().unwrap().into()))
        .collect()
}
fn system(q: &Value) -> &str {
    q["messages"][0]["content"].as_str().unwrap()
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.app.media.parent().unwrap());
    }
}

#[tokio::test]
async fn a_second_sister_joins_in() {
    let (llm, log) = model(|q| {
        if system(q).contains("voicing Priya") { "Priya: Coming! Neha: hi".into() } else { "Neha: I heard that!".into() }
    })
    .await;
    let h = home(&llm).await;
    let (mom, priya, neha) = (h.add("Sunita", "mother", 0.0), h.add("Priya", "sister", 0.0), h.add("Neha", "sister", 0.0));
    let ev = h.say("Sister, come here").await;
    assert_eq!(spoken(&ev), [(priya.id, "Coming! Neha: hi".into()), (neha.id, "I heard that!".into())]);
    let log = log.lock().unwrap();
    // Neha heard both Sam and Priya before she spoke.
    assert_eq!(log[1]["messages"][1]["content"], "Sam: Sister, come here\nPriya: Coming! Neha: hi");
    assert!(system(&log[1]).contains("just brought up"));
    assert_eq!(h.app.store.messages(Some(mom.id), 0, 10).unwrap().len(), 3);
}

#[tokio::test]
async fn overhearing_can_stay_quiet_and_away_members_hear_nothing() {
    let (llm, _) = model(|q| if system(q).contains("overhearing") { "[PASS]".into() } else { "Hello dear.".into() }).await;
    let h = home(&llm).await;
    let (mom, away) = (h.add("Sunita", "mother", 0.0), h.add("Rahul", "friend", 1.0));
    h.app.store.patch::<Member>(away.id, &json!({"listening": false})).unwrap();
    let chatty = h.add("Neha", "sister", 1.0);
    for _ in 0..5 {
        let ev = h.say("Mom, I'm home").await;
        assert_eq!(spoken(&ev), [(mom.id, "Hello dear.".into())]);
        assert_eq!(ev.last().unwrap()["type"], "done");
    }
    let ev = h.say("Rahul, are you there?").await;
    assert!(ev.iter().any(|e| e["type"] == "notice" && e["text"].as_str().unwrap().contains("Rahul")));
    assert!(h.app.store.messages(Some(away.id), 0, 10).unwrap().is_empty());
    assert!(!h.app.store.messages(Some(chatty.id), 0, 10).unwrap().is_empty());
}

#[tokio::test]
async fn interrupting_keeps_what_was_said() {
    let (llm, _) = model(|q| if q["messages"].to_string().contains("Stop") { "Okay.".into() } else { "Once upon SLOW a time".into() }).await;
    let h = Arc::new(home(&llm).await);
    h.add("Sunita", "mother", 0.0);
    let h2 = h.clone();
    let first = tokio::spawn(async move { h2.say("Mom, tell me a story").await });
    for _ in 0..100 {
        if h.app.speaking.try_lock().is_err() { break }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    let ev = tokio::time::timeout(Duration::from_secs(5), h.say("Stop")).await.expect("the new turn must not wait");
    assert_eq!(spoken(&ev)[0].1, "Okay.");
    first.await.unwrap();
    let texts: Vec<_> = h.app.store.messages(None, 0, 10).unwrap().into_iter().map(|m| m.text).collect();
    assert_eq!(texts, ["Mom, tell me a story", "Once upon", "Stop", "Okay."]);
}

#[tokio::test]
async fn learning_and_background_reach_the_prompt() {
    let (llm, log) = model(|q| {
        if system(q).contains("long-term memory") {
            r#"Here: [{"fact":"Sam has an exam on Friday","importance":4},{"fact":"Sam has an exam on Friday.","importance":4},{"nope":1}]"#.into()
        } else {
            "Good luck!".into()
        }
    })
    .await;
    let h = home(&llm).await;
    let mom = h.add("Sunita", "mother", 0.0);
    let form = reqwest::multipart::Form::new().part("file", reqwest::multipart::Part::bytes(&b"Sunita taught physics in Pune."[..]).file_name("bio.txt"));
    let r = h.http.post(format!("{}/api/members/{}/sources", h.url, mom.id)).multipart(form).send().await.unwrap();
    assert!(r.status().is_success(), "{}", r.text().await.unwrap());
    h.say("I have an exam on Friday").await;
    assert!(chat::learn(&h.app, &mom, 1).await.unwrap() >= 1);
    let mom = h.app.store.get::<Member>(mom.id).unwrap().unwrap();
    assert_eq!(chat::learn(&h.app, &mom, 1).await.unwrap(), 0, "nothing new to learn");
    h.say("What did you teach?").await;
    let log = log.lock().unwrap();
    let s = system(log.last().unwrap());
    assert!(s.contains("Sam has an exam on Friday") && s.contains("taught physics in Pune"), "{s}");
}

#[tokio::test]
async fn problems_are_reported() {
    let h = home("http://127.0.0.1:9").await;
    let mom = h.add("Sunita", "mother", 0.0);
    let ev = h.say("Hi").await;
    assert!(ev.iter().any(|e| e["type"] == "error" && e["text"].as_str().unwrap().contains("Is it running?")), "{ev:?}");
    let s = h.app.store.settings().unwrap();
    h.app.store.save_settings(&Settings { default_provider: None, ..s }).unwrap();
    let ev = h.say("Hi").await;
    assert!(ev.iter().any(|e| e["type"] == "error" && e["member"] == mom.id));
}

#[tokio::test]
async fn other_websites_are_kept_out() {
    let h = home("http://127.0.0.1:9").await;
    let post = |k: &'static str, v: &'static str| h.http.post(format!("{}/api/chat/stop", h.url)).header(k, v).send();
    assert_eq!(post("origin", "https://evil.example").await.unwrap().status(), 403);
    assert_eq!(post("origin", "null").await.unwrap().status(), 403);
    assert_eq!(post("host", "evil.example").await.unwrap().status(), 403);
    assert_eq!(post("x-ok", "1").await.unwrap().status(), 200);
    let r = h.http.get(format!("{}/media/..%2Ffamily.db", h.url)).send().await.unwrap();
    assert_eq!(r.status(), 404);
}

/// Photos queue up, failures stay visible, and a finished head replaces its source file.
#[tokio::test]
async fn heads_are_made_in_the_background() {
    let h = home("http://127.0.0.1:1").await;
    *h.app.heads.make.lock().unwrap() = |_, input, tick| {
        tick(0.5);
        if input[0] == 1 { anyhow::bail!("blurry") } else { Ok(b"HEADxyz".to_vec()) }
    };
    let send = |first: u8, len: usize| {
        let mut b = vec![0u8; len];
        b[0] = first;
        let part = reqwest::multipart::Part::bytes;
        let f = reqwest::multipart::Form::new().text("avatar", r#"{"name":"Asha","kind":"head"}"#).part("photo", part(vec![0xFF, 0xD8, 1])).part("source", part(b));
        h.http.post(format!("{}/api/avatars", h.url)).multipart(f).send()
    };
    let full = crate::sculpt::INPUT;
    assert!(!send(0, full - 1).await.unwrap().status().is_success());
    let good: Avatar = send(0, full).await.unwrap().json().await.unwrap();
    let bad: Avatar = send(1, full).await.unwrap().json().await.unwrap();
    let source = h.app.media.join(good.source.clone().unwrap());
    assert!(source.is_file() && crate::heads::waiting(&good));

    tokio::spawn(crate::heads::work(h.app.clone()));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h.app.store.get::<Avatar>(good.id).unwrap().unwrap().model.is_none(), "nothing happens before the builder is installed");
    std::fs::create_dir_all(h.app.heads.path().parent().unwrap()).unwrap();
    std::fs::write(h.app.heads.path(), b"weights").unwrap();
    h.app.heads.wake();
    let (mut a, mut b) = (good, bad);
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        a = h.app.store.get(a.id).unwrap().unwrap();
        b = h.app.store.get(b.id).unwrap().unwrap();
        if a.model.is_some() && b.error.is_some() {
            break;
        }
    }
    assert_eq!(std::fs::read(h.app.media.join(a.model.unwrap())).unwrap(), b"HEADxyz");
    assert!(a.source.is_none() && !source.exists());

    // The window then makes the face from the photo; a second fit replaces the first, and deleting leaves nothing behind.
    let fit = |id: i64, b: &'static [u8]| {
        let f = reqwest::multipart::Form::new().part("face", reqwest::multipart::Part::bytes(b).file_name("s"));
        h.http.post(format!("{}/api/avatars/{id}/face", h.url)).multipart(f).send()
    };
    assert!(!fit(a.id, b"GIF89a").await.unwrap().status().is_success());
    let one: Avatar = fit(a.id, b"\xFF\xD8one").await.unwrap().json().await.unwrap();
    let two: Avatar = fit(a.id, b"\xFF\xD8two").await.unwrap().json().await.unwrap();
    let (one, two) = (h.app.media.join(one.face.unwrap()), h.app.media.join(two.face.unwrap()));
    assert!(!one.exists() && std::fs::read(&two).unwrap() == b"\xFF\xD8two");
    assert!(h.http.delete(format!("{}/api/avatars/{}", h.url, a.id)).send().await.unwrap().status().is_success());
    assert!(!two.exists());
    let files = std::fs::read_dir(&h.app.media).unwrap().count();
    assert!(!fit(a.id, b"\xFF\xD8late").await.unwrap().status().is_success());
    assert_eq!(std::fs::read_dir(&h.app.media).unwrap().count(), files);
    assert_eq!((b.error.as_deref(), b.model), (Some("blurry"), None));
    assert!(b.photo.is_some(), "the photo is still shown");
}

#[tokio::test]
async fn copied_voices_are_set_only_by_a_recording() {
    let h = home("http://127.0.0.1:1").await;
    let m = h.add("Asha", "sister", 0.5);
    let url = format!("{}/api/members/{}", h.url, m.id);
    let secret = h.app.media.join("keep.voice");
    std::fs::write(&secret, b"x").unwrap();
    let evil = json!({ "name": "Asha", "voiceprint": { "file": "../../secret", "base": 1 } });
    let m: Member = h.http.patch(&url).json(&evil).send().await.unwrap().json().await.unwrap();
    assert!(m.voiceprint.is_none());
    let new = json!({ "name": "Neha", "relationship": "sister", "voiceprint": { "file": "keep.voice", "base": 1 } });
    let n: Member = h.http.post(format!("{}/api/members", h.url)).json(&new).send().await.unwrap().json().await.unwrap();
    assert!(n.voiceprint.is_none());
    h.http.delete(format!("{}/api/members/{}", h.url, n.id)).send().await.unwrap();
    assert!(secret.is_file());
    let r = h.http.post(format!("{url}/voice")).body(vec![0u8; 4 * 24000 * 6]).send().await.unwrap();
    assert!(!r.status().is_success(), "nothing is copied before the copier is installed");
    // Removing a voice also removes its file.
    let v = json!({ "voiceprint": Voiceprint { file: "keep.voice".into(), base: 1 } });
    h.app.store.patch::<Member>(m.id, &v).unwrap();
    let m: Member = h.http.delete(format!("{url}/voice")).send().await.unwrap().json().await.unwrap();
    assert!(m.voiceprint.is_none() && !secret.exists());
}

#[tokio::test]
async fn clearing_memory_forgets_everything_for_one_person() {
    let h = home("http://127.0.0.1:1").await;
    let (a, b) = (h.add("Asha", "sister", 0.5), h.add("Neha", "sister", 0.5));
    for m in [&a, &b] {
        h.app.store.add_memory(m.id, "Sam has an exam on Friday", 3).unwrap();
    }
    let last = h.app.store.add_message(None, "Sam", "I moved to Pune", &[a.id, b.id]).unwrap();
    let url = format!("{}/api/members/{}/memories", h.url, a.id);
    let r: Value = h.http.delete(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["removed"], 1);
    assert!(h.app.store.memories(a.id).unwrap().is_empty());
    assert!(h.app.store.messages(Some(a.id), 0, 80).unwrap().is_empty(), "past talk is no longer recalled");
    assert_eq!(h.app.store.get::<Member>(a.id).unwrap().unwrap().learned_upto, last.id);
    // Neha and the visible conversation are untouched.
    assert_eq!(h.app.store.memories(b.id).unwrap().len(), 1);
    assert_eq!(h.app.store.messages(Some(b.id), 0, 80).unwrap().len(), 1);
    assert_eq!(h.app.store.messages(None, 0, 80).unwrap().len(), 1);
    // New things are remembered again.
    h.app.store.add_message(None, "Sam", "I like tea", &[a.id]).unwrap();
    assert_eq!(h.app.store.messages(Some(a.id), 0, 80).unwrap().len(), 1);
    assert!(!h.http.delete(format!("{}/api/members/999/memories", h.url)).send().await.unwrap().status().is_success());
}

#[tokio::test]
async fn the_whole_family_can_forget_at_once() {
    let h = home("http://127.0.0.1:1").await;
    let family = [h.add("Asha", "sister", 0.5), h.add("Neha", "sister", 0.5)];
    let ids = family.each_ref().map(|m| m.id);
    for id in ids {
        h.app.store.add_memory(id, "Sam has an exam on Friday", 3).unwrap();
    }
    h.app.store.add_message(None, "Sam", "I moved to Pune", &ids).unwrap();
    let url = format!("{}/api/memories", h.url);
    let counts: Value = h.http.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(counts, json!([{ "name": "Asha", "count": 1 }, { "name": "Neha", "count": 1 }]));
    let r: Value = h.http.delete(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["removed"], 2);
    for id in ids {
        assert!(h.app.store.memories(id).unwrap().is_empty());
        assert!(h.app.store.messages(Some(id), 0, 80).unwrap().is_empty());
    }
    assert_eq!(h.app.store.messages(None, 0, 80).unwrap().len(), 1, "the visible conversation stays");
}

#[tokio::test]
async fn a_character_brings_psychology_and_boundaries_to_the_prompt() {
    let (llm, log) = model(|_| "Aha.".into()).await;
    let h = home(&llm).await;
    let r = h.http.post(format!("{}/api/members", h.url)).json(&json!({
        "name": "Verma", "relationship": "Doctor", "gender": "woman", "circle": "Clinic", "scene": "A check-up.",
        "psychology": "Hates being rushed.", "traits": {"calm": 2, "gentle": -1, "strict": 0, "unknown": 1},
        "boundaries": "Never name a medicine."
    })).send().await.unwrap();
    assert!(r.status().is_success());
    h.say("डॉक्टर मुझे बुखार है").await;
    let q = log.lock().unwrap()[0].clone();
    let s = system(&q);
    for part in ["Sam's Doctor, a woman", "A check-up.", "Very calm and steady", "Somewhat blunt and direct", "Hates being rushed.", "speech recognition"] {
        assert!(s.contains(part), "{part} is missing from {s}");
    }
    assert!(!s.contains("strict") && !s.contains("unknown"));
    assert!(s.contains("Reply in Hindi"));
    h.say("Doctor, can we speak English?").await;
    assert!(system(log.lock().unwrap().last().unwrap()).contains("Reply in English"));
    // Boundaries come last, after every other section.
    assert!(s.rfind("\n## ").unwrap() < s.find("Never name a medicine.").unwrap());
}

#[tokio::test]
async fn only_the_chosen_group_is_in_the_room() {
    let (llm, _) = model(|_| "Yes?".into()).await;
    let h = home(&llm).await;
    let mom = h.add("Sunita", "Mother", 1.0);
    let doc = h.app.store.insert(Member { circle: "Clinic".into(), ..person(0, "Verma", "Doctor") }).unwrap();
    assert_eq!(mom.circle, "Family");
    let say = |text: &'static str| {
        let r = h.http.post(format!("{}/api/chat", h.url)).json(&json!({"text": text, "circle": "Clinic"})).send();
        async { r.await.unwrap().text().await.unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Value>>() }
    };
    let ev = say("hello").await;
    assert_eq!(spoken(&ev).iter().map(|s| s.0).collect::<Vec<_>>(), [doc.id]);
    assert!(h.app.store.messages(Some(mom.id), 0, 9).unwrap().is_empty());
    let ev = say("Sunita, are you there?").await;
    assert!(ev.iter().any(|e| e["type"] == "notice" && e["text"].as_str().unwrap().contains("Sunita is in Family")));
}
