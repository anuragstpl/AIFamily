//! One streaming interface over Ollama, any OpenAI-compatible server, and Anthropic.
use crate::store::{Provider, ProviderKind};
use anyhow::{Context, Result, anyhow, bail};
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;

const SERVICE: &str = "AIFamily";

fn entry(provider: i64) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, &format!("provider-{provider}"))?)
}
pub fn save_key(provider: i64, key: &str) -> Result<()> {
    entry(provider)?.set_password(key).context("saving the API key to the system credential store")
}
pub fn delete_key(provider: i64) {
    if let Ok(e) = entry(provider) {
        let _ = e.delete_credential();
    }
}
fn load_key(p: &Provider) -> Result<Option<String>> {
    if !p.has_key {
        return Ok(None);
    }
    entry(p.id)?.get_password().map(Some).context("reading the API key from the system credential store")
}

fn auth(p: &Provider, r: reqwest::RequestBuilder) -> Result<reqwest::RequestBuilder> {
    let key = load_key(p)?;
    Ok(match (p.kind, key) {
        (ProviderKind::Anthropic, k) => {
            r.header("anthropic-version", "2023-06-01").header("x-api-key", k.context("This provider needs an API key.")?)
        }
        (_, Some(k)) => r.bearer_auth(k),
        _ => r,
    })
}

fn url(p: &Provider, path: &str) -> String {
    format!("{}{}", p.base_url.trim_end_matches('/'), path)
}

async fn send(p: &Provider, r: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let res = r.send().await.map_err(|e| {
        if e.is_connect() {
            anyhow!("Can't reach {} at {}. Is it running?", p.name, p.base_url)
        } else {
            anyhow!("{} request failed: {e}", p.name)
        }
    })?;
    if res.status().is_success() {
        return Ok(res);
    }
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let msg = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().or(v["error"].as_str()).map(String::from))
        .unwrap_or_else(|| body.chars().take(200).collect());
    bail!("{} answered {status}: {msg}", p.name)
}

pub async fn models(http: &reqwest::Client, p: &Provider) -> Result<Vec<String>> {
    let path = match p.kind {
        ProviderKind::Ollama => "/api/tags",
        ProviderKind::Openai => "/models",
        ProviderKind::Anthropic => "/v1/models?limit=100",
    };
    let r = auth(p, http.get(url(p, path)).timeout(Duration::from_secs(15)))?;
    let v: Value = send(p, r).await?.json().await?;
    let (list, field) = if p.kind == ProviderKind::Ollama { (&v["models"], "name") } else { (&v["data"], "id") };
    let list = list.as_array().context("Unexpected reply while listing models.")?;
    Ok(list.iter().filter_map(|m| m[field].as_str().map(String::from)).collect())
}

fn body(kind: ProviderKind, model: &str, system: &str, turns: &[(&str, String)]) -> Value {
    let msgs = turns.iter().map(|(r, t)| json!({"role": r, "content": t}));
    if kind == ProviderKind::Anthropic {
        // Current Claude models reject sampling parameters and decide on thinking themselves,
        // so max_tokens leaves room for that and low effort keeps conversation snappy.
        let mut b = json!({"model": model, "max_tokens": 4096, "stream": true, "system": system, "messages": msgs.collect::<Vec<_>>()});
        if !model.contains("-4-5") {
            b["output_config"] = json!({"effort": "low"});
        }
        return b;
    }
    let all: Vec<Value> = std::iter::once(json!({"role": "system", "content": system})).chain(msgs).collect();
    let mut b = json!({"model": model, "stream": true, "messages": all});
    if kind == ProviderKind::Ollama {
        b["think"] = json!(false);
        b["keep_alive"] = json!("15m");
        b["options"] = json!({"num_ctx": 8192, "num_predict": 1024});
    }
    b
}

/// Text carried by one line of a streaming response.
fn delta(kind: ProviderKind, line: &str) -> Result<Option<String>> {
    let data = match kind {
        ProviderKind::Ollama => line.trim(),
        _ => match line.strip_prefix("data:") {
            Some(d) => d.trim(),
            None => return Ok(None),
        },
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(data).context("Unexpected streaming reply.")?;
    if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
        bail!("{}", e["message"].as_str().or(e.as_str()).unwrap_or("The model reported an error."));
    }
    if kind == ProviderKind::Anthropic && v["delta"]["stop_reason"] == "refusal" {
        bail!("The model declined to answer that.");
    }
    let t = match kind {
        ProviderKind::Ollama => &v["message"]["content"],
        ProviderKind::Openai => &v["choices"][0]["delta"]["content"],
        ProviderKind::Anthropic => &v["delta"]["text"],
    };
    Ok(t.as_str().filter(|t| !t.is_empty()).map(String::from))
}

pub fn stream(
    http: reqwest::Client,
    p: Provider,
    model: String,
    system: String,
    turns: Vec<(&'static str, String)>,
) -> impl Stream<Item = Result<String>> + Send {
    async_stream::try_stream! {
        let path = match p.kind {
            ProviderKind::Ollama => "/api/chat",
            ProviderKind::Openai => "/chat/completions",
            ProviderKind::Anthropic => "/v1/messages",
        };
        let req = auth(&p, http.post(url(&p, path)))?.json(&body(p.kind, &model, &system, &turns));
        let mut bytes = send(&p, req).await?.bytes_stream();
        let mut buf: Vec<u8> = vec![];
        loop {
            // Local models can take a while to load; this only guards against a dead connection.
            let next = tokio::time::timeout(Duration::from_secs(180), bytes.next()).await
                .map_err(|_| anyhow!("{} stopped responding.", p.name))?;
            let end = next.is_none();
            if let Some(b) = next { buf.extend_from_slice(&b?); }
            if end { buf.push(b'\n'); }
            while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=i).collect();
                if let Some(t) = delta(p.kind, &String::from_utf8_lossy(&line))? { yield t; }
            }
            if end { break; }
        }
    }
}

pub async fn complete(http: &reqwest::Client, p: &Provider, model: &str, system: &str, user: String) -> Result<String> {
    let s = stream(http.clone(), p.clone(), model.into(), system.into(), vec![("user", user)]);
    futures_util::pin_mut!(s);
    let mut out = String::new();
    while let Some(t) = s.next().await {
        out.push_str(&t?);
    }
    Ok(out)
}

/// The first JSON value starting with `open` in a chatty reply.
pub fn find_json(text: &str, open: char) -> Option<Value> {
    let text = text.rsplit("</think>").next()?;
    text.match_indices(open).find_map(|(i, _)| {
        serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>().next()?.ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deltas() {
        let d = |k, l| delta(k, l).unwrap();
        assert_eq!(d(ProviderKind::Ollama, r#"{"message":{"content":"hi"},"done":false}"#), Some("hi".into()));
        assert_eq!(d(ProviderKind::Openai, r#"data: {"choices":[{"delta":{"content":"hi"}}]}"#), Some("hi".into()));
        assert_eq!(d(ProviderKind::Openai, r#"data: {"choices":[],"usage":{}}"#), None);
        assert_eq!(d(ProviderKind::Openai, "data: [DONE]"), None);
        assert_eq!(d(ProviderKind::Anthropic, "event: content_block_delta"), None);
        assert_eq!(d(ProviderKind::Anthropic, r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}"#), Some("hi".into()));
        assert_eq!(d(ProviderKind::Anthropic, r#"data: {"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"x"}}"#), None);
        assert!(delta(ProviderKind::Ollama, r#"{"error":"model not found"}"#).is_err());
    }
    #[test]
    fn json_in_prose() {
        assert_eq!(find_json("Sure [here]:\n```json\n[{\"a\":1}]\n```", '['), Some(json!([{"a":1}])));
        assert_eq!(find_json("none", '['), None);
    }
}
