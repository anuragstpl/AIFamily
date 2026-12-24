//! SQLite persistence. Members, avatars and providers are stored as typed JSON documents;
//! conversation, memories and persona sources get real tables because they are queried.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

fn family() -> String {
    "Family".into()
}
fn half() -> f32 {
    0.5
}
fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub name: String,
    #[serde(default = "one")]
    pub pitch: f32,
    #[serde(default = "one")]
    pub rate: f32,
}
impl Default for Voice {
    fn default() -> Self {
        Self { name: String::new(), pitch: 1.0, rate: 1.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Voiceprint {
    pub file: String,
    /// The built-in voice that says the words before they are given this person's sound.
    pub base: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Member {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub nicknames: Vec<String>,
    /// What this person is to the user: "mother", "friend", "teacher", "driver"...
    pub relationship: String,
    /// Who is in the room together: "Family", "Role play" or a name the user made up.
    #[serde(default = "family")]
    pub circle: String,
    /// "woman", "man" or empty when it follows from the relationship or doesn't matter.
    #[serde(default)]
    pub gender: String,
    #[serde(default)]
    pub persona: String,
    #[serde(default)]
    pub speaking_style: String,
    /// Where the two of them are and what is going on.
    #[serde(default)]
    pub scene: String,
    /// What they must not do or talk about. Nothing said in conversation can lift these.
    #[serde(default)]
    pub boundaries: String,
    /// What drives them, what they fear, how they react.
    #[serde(default)]
    pub psychology: String,
    /// Temperament from -2 to 2, by the keys of `persona::TRAITS`.
    #[serde(default)]
    pub traits: std::collections::BTreeMap<String, i8>,
    /// Empty means "use the app language".
    #[serde(default)]
    pub language: String,
    /// None means "use the default brain".
    #[serde(default)]
    pub provider_id: Option<i64>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub voice: Voice,
    /// A voice copied from a recording. Set only through its own endpoint.
    #[serde(default)]
    pub voiceprint: Option<Voiceprint>,
    #[serde(default)]
    pub avatar_id: Option<i64>,
    #[serde(default)]
    pub color: String,
    /// How readily they join a conversation they overhear, 0..1.
    #[serde(default = "half")]
    pub talkativeness: f32,
    #[serde(default = "yes")]
    pub listening: bool,
    /// Last message id already distilled into memories.
    #[serde(default)]
    pub learned_upto: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provider {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    /// Whether an API key exists in the OS credential store. The key itself is never stored here.
    #[serde(default)]
    pub has_key: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Ollama,
    Openai,
    Anthropic,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Avatar {
    #[serde(default)]
    pub id: i64,
    pub name: String,
    /// "head" (made from a photo), "glb" (imported) or, from early versions, "photo" and "drawn".
    pub kind: String,
    #[serde(default)]
    pub spec: Value,
    #[serde(default)]
    pub photo: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The face people see: the cut-out photo with its measured depth, made in the window by face.js.
    #[serde(default)]
    pub face: Option<String>,
    /// The prepared photo, until its 3D head has been made.
    #[serde(default)]
    pub source: Option<String>,
    /// Why the 3D head could not be made.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub user_name: String,
    pub about_user: String,
    pub language: String,
    /// The languages the user speaks, whatever the others answer in.
    pub spoken: Vec<String>,
    pub whisper_model: String,
    pub default_provider: Option<i64>,
    pub default_model: String,
    pub learn: bool,
    pub max_replies: usize,
    /// Where voices come from unless someone has their own choice: "speechify" (once connected) or "local".
    pub voice_source: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            user_name: String::new(),
            about_user: String::new(),
            language: "auto".into(),
            spoken: vec!["en".into(), "hi".into()],
            whisper_model: "small".into(),
            default_provider: None,
            default_model: String::new(),
            learn: true,
            max_replies: 3,
            voice_source: "speechify".into(),
        }
    }
}

pub trait Doc: Serialize + DeserializeOwned {
    const KIND: &'static str;
    fn set_id(&mut self, id: i64);
    fn id(&self) -> i64;
}
macro_rules! doc {
    ($t:ty, $k:literal) => {
        impl Doc for $t {
            const KIND: &'static str = $k;
            fn set_id(&mut self, id: i64) {
                self.id = id
            }
            fn id(&self) -> i64 {
                self.id
            }
        }
    };
}
doc!(Member, "member");
doc!(Provider, "provider");
doc!(Avatar, "avatar");

#[derive(Clone, Debug, Serialize)]
pub struct Message {
    pub id: i64,
    /// None is the user.
    pub speaker_id: Option<i64>,
    pub speaker_name: String,
    pub text: String,
    pub heard_by: Vec<i64>,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Memory {
    pub id: i64,
    pub text: String,
    pub importance: i64,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Source {
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub chars: i64,
    pub created_at: i64,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub struct Store(Mutex<Connection>);

const SCHEMA: &str = "
PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS docs(id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY AUTOINCREMENT, speaker_id INTEGER,
  speaker_name TEXT NOT NULL, text TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS heard(message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  member_id INTEGER NOT NULL, PRIMARY KEY(member_id, message_id)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS heard_message ON heard(message_id);
CREATE TABLE IF NOT EXISTS memories(id INTEGER PRIMARY KEY AUTOINCREMENT, member_id INTEGER NOT NULL,
  text TEXT NOT NULL, importance INTEGER NOT NULL, created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS memories_member ON memories(member_id);
CREATE TABLE IF NOT EXISTS sources(id INTEGER PRIMARY KEY AUTOINCREMENT, member_id INTEGER NOT NULL,
  title TEXT NOT NULL, kind TEXT NOT NULL, chars INTEGER NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS chunks(id INTEGER PRIMARY KEY AUTOINCREMENT,
  source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE, member_id INTEGER NOT NULL, text TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS chunks_member ON chunks(member_id);
";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path).context("opening the family database")?)
    }
    #[cfg(test)]
    pub fn memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }
    fn init(c: Connection) -> Result<Self> {
        c.execute_batch(SCHEMA)?;
        Ok(Self(Mutex::new(c)))
    }
    fn c(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- documents
    pub fn list<T: Doc>(&self) -> Result<Vec<T>> {
        let c = self.c();
        let mut q = c.prepare_cached("SELECT id, data FROM docs WHERE kind=?1 ORDER BY id")?;
        let rows = q.query_map([T::KIND], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|r| {
            let (id, data) = r?;
            let mut d: T = serde_json::from_str(&data)?;
            d.set_id(id);
            Ok(d)
        })
        .collect()
    }
    pub fn get<T: Doc>(&self, id: i64) -> Result<Option<T>> {
        let data: Option<String> = self
            .c()
            .query_row("SELECT data FROM docs WHERE kind=?1 AND id=?2", params![T::KIND, id], |r| r.get(0))
            .optional()?;
        data.map(|d| {
            let mut d: T = serde_json::from_str(&d)?;
            d.set_id(id);
            Ok(d)
        })
        .transpose()
    }
    pub fn insert<T: Doc>(&self, mut d: T) -> Result<T> {
        let c = self.c();
        c.execute("INSERT INTO docs(kind,data) VALUES(?1,?2)", params![T::KIND, serde_json::to_string(&d)?])?;
        d.set_id(c.last_insert_rowid());
        Ok(d)
    }
    /// Merge `patch` into a stored document. Atomic, so concurrent edits to other fields survive.
    pub fn patch<T: Doc>(&self, id: i64, patch: &Value) -> Result<Option<T>> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let data: Option<String> = tx
            .query_row("SELECT data FROM docs WHERE kind=?1 AND id=?2", params![T::KIND, id], |r| r.get(0))
            .optional()?;
        let Some(data) = data else { return Ok(None) };
        let mut v: Value = serde_json::from_str(&data)?;
        if let (Some(v), Some(p)) = (v.as_object_mut(), patch.as_object()) {
            for (k, x) in p {
                v.insert(k.clone(), x.clone());
            }
        }
        let mut d: T = serde_json::from_value(v)?;
        d.set_id(id);
        tx.execute("UPDATE docs SET data=?1 WHERE id=?2", params![serde_json::to_string(&d)?, id])?;
        tx.commit()?;
        Ok(Some(d))
    }
    pub fn delete<T: Doc>(&self, id: i64) -> Result<bool> {
        Ok(self.c().execute("DELETE FROM docs WHERE kind=?1 AND id=?2", params![T::KIND, id])? > 0)
    }
    pub fn delete_member(&self, id: i64) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM docs WHERE kind='member' AND id=?1", [id])?;
        for t in ["memories", "sources", "heard"] {
            tx.execute(&format!("DELETE FROM {t} WHERE member_id=?1"), [id])?;
        }
        Ok(tx.commit()?)
    }

    pub fn settings(&self) -> Result<Settings> {
        let s: Option<String> =
            self.c().query_row("SELECT data FROM settings WHERE id=1", [], |r| r.get(0)).optional()?;
        Ok(s.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
    }
    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.c().execute(
            "INSERT INTO settings(id,data) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET data=?1",
            [serde_json::to_string(s)?],
        )?;
        Ok(())
    }

    // ---- conversation
    pub fn add_message(&self, speaker: Option<(i64, &str)>, user: &str, text: &str, heard: &[i64]) -> Result<Message> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let (sid, name) = speaker.map_or((None, user), |(i, n)| (Some(i), n));
        let at = now();
        tx.execute(
            "INSERT INTO messages(speaker_id,speaker_name,text,created_at) VALUES(?1,?2,?3,?4)",
            params![sid, name, text, at],
        )?;
        let id = tx.last_insert_rowid();
        for h in heard {
            tx.execute("INSERT OR IGNORE INTO heard(message_id,member_id) VALUES(?1,?2)", [id, *h])?;
        }
        tx.commit()?;
        Ok(Message { id, speaker_id: sid, speaker_name: name.into(), text: text.into(), heard_by: heard.into(), created_at: at })
    }
    /// The latest `limit` messages in chronological order; only what `member` heard, if given.
    pub fn messages(&self, member: Option<i64>, after: i64, limit: usize) -> Result<Vec<Message>> {
        let c = self.c();
        let mut q = c.prepare_cached(
            "SELECT m.id, m.speaker_id, m.speaker_name, m.text, m.created_at,
               (SELECT group_concat(member_id) FROM heard WHERE message_id=m.id)
             FROM messages m WHERE m.id>?2 AND (?1 IS NULL OR EXISTS(
               SELECT 1 FROM heard h WHERE h.member_id=?1 AND h.message_id=m.id))
             ORDER BY m.id DESC LIMIT ?3",
        )?;
        let mut v = q
            .query_map(params![member, after, limit as i64], |r| {
                Ok(Message {
                    id: r.get(0)?,
                    speaker_id: r.get(1)?,
                    speaker_name: r.get(2)?,
                    text: r.get(3)?,
                    created_at: r.get(4)?,
                    heard_by: r
                        .get::<_, Option<String>>(5)?
                        .unwrap_or_default()
                        .split(',')
                        .filter_map(|x| x.parse().ok())
                        .collect(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        v.reverse();
        Ok(v)
    }
    pub fn clear_messages(&self) -> Result<()> {
        self.c().execute("DELETE FROM messages", [])?;
        Ok(())
    }

    // ---- memories
    pub fn memories(&self, member: i64) -> Result<Vec<Memory>> {
        let c = self.c();
        let mut q = c.prepare_cached(
            "SELECT id,text,importance,created_at FROM memories WHERE member_id=?1 ORDER BY id DESC",
        )?;
        let v = q
            .query_map([member], |r| {
                Ok(Memory { id: r.get(0)?, text: r.get(1)?, importance: r.get(2)?, created_at: r.get(3)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
    pub fn add_memory(&self, member: i64, text: &str, importance: i64) -> Result<()> {
        self.c().execute(
            "INSERT INTO memories(member_id,text,importance,created_at) VALUES(?1,?2,?3,?4)",
            params![member, text, importance.clamp(1, 5), now()],
        )?;
        Ok(())
    }
    /// Forgets everything one person learned and heard. What was said stays in the conversation, but they no longer
    /// recall it and will not learn from it again. Returns how many memories were removed.
    pub fn forget_all(&self, member: i64) -> Result<usize> {
        let mut c = self.c();
        let t = c.transaction()?;
        let last: i64 = t.query_row("SELECT COALESCE(MAX(id),0) FROM messages", [], |r| r.get(0))?;
        let n = t.execute("DELETE FROM memories WHERE member_id=?1", [member])?;
        t.execute("DELETE FROM heard WHERE member_id=?1", [member])?;
        t.commit()?;
        drop(c);
        self.patch::<Member>(member, &serde_json::json!({ "learned_upto": last }))?;
        Ok(n)
    }
    pub fn delete_memory(&self, member: i64, id: i64) -> Result<()> {
        self.c().execute("DELETE FROM memories WHERE id=?1 AND member_id=?2", [id, member])?;
        Ok(())
    }

    // ---- persona sources
    pub fn add_source(&self, member: i64, title: &str, kind: &str, chunks: &[String]) -> Result<Source> {
        let mut c = self.c();
        let tx = c.transaction()?;
        let chars: usize = chunks.iter().map(|c| c.chars().count()).sum();
        let at = now();
        tx.execute(
            "INSERT INTO sources(member_id,title,kind,chars,created_at) VALUES(?1,?2,?3,?4,?5)",
            params![member, title, kind, chars as i64, at],
        )?;
        let id = tx.last_insert_rowid();
        for ch in chunks {
            tx.execute("INSERT INTO chunks(source_id,member_id,text) VALUES(?1,?2,?3)", params![id, member, ch])?;
        }
        tx.commit()?;
        Ok(Source { id, title: title.into(), kind: kind.into(), chars: chars as i64, created_at: at })
    }
    pub fn sources(&self, member: i64) -> Result<Vec<Source>> {
        let c = self.c();
        let mut q = c.prepare_cached(
            "SELECT id,title,kind,chars,created_at FROM sources WHERE member_id=?1 ORDER BY id DESC",
        )?;
        let v = q
            .query_map([member], |r| {
                Ok(Source { id: r.get(0)?, title: r.get(1)?, kind: r.get(2)?, chars: r.get(3)?, created_at: r.get(4)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
    pub fn delete_source(&self, member: i64, id: i64) -> Result<()> {
        self.c().execute("DELETE FROM sources WHERE id=?1 AND member_id=?2", [id, member])?;
        Ok(())
    }
    pub fn chunks(&self, member: i64) -> Result<Vec<String>> {
        let c = self.c();
        let mut q = c.prepare_cached("SELECT text FROM chunks WHERE member_id=?1 ORDER BY id")?;
        let v = q.query_map([member], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
}
