//! Decides who answers, who joins in, and turns raw model output into one person's spoken line.
use crate::names::{relation_words, same_name, words};
use crate::store::Member;

#[derive(Debug, Default, PartialEq)]
pub struct Cast {
    /// Spoken to directly; they answer in this order.
    pub direct: Vec<i64>,
    /// Talked about, or sharing the word used ("sis" with two sisters): expected to join in.
    pub mentioned: Vec<i64>,
}

const LEAD_INS: &[&str] = &[
    "hey", "hi", "hello", "ok", "okay", "oh", "so", "and", "listen", "dear", "yo", "good", "morning", "evening",
    "night", "please", "arre", "are", "suno", "aur", "namaste", "haan", "अरे", "सुनो", "और", "नमस्ते", "हेलो", "हैलो", "हलो", "हाय", "हाँ", "हां", "जी",
    "नमस्कार", "अच्छा", "ओके", "सुनिए",
];
const POSSESSIVES: &[&str] = &["my", "your", "his", "her", "our", "their", "the", "a", "meri", "mera", "mere", "मेरी", "मेरा", "मेरे"];
const EVERYONE: &[&str] = &["everyone", "everybody", "family", "guys", "sab", "sabhi", "सब", "सभी", "सबको"];

enum Hit {
    Name,
    Relation,
}

fn hit(m: &Member, w: &str) -> Option<Hit> {
    let named = words(&m.name).iter().any(|n| n.chars().count() > 1 && same_name(n, w))
        || m.nicknames.iter().flat_map(|n| words(n)).any(|n| same_name(&n, w));
    if named {
        return Some(Hit::Name);
    }
    let rel = relation_words(&m.relationship).contains(&w) || words(&m.relationship) == [w];
    rel.then_some(Hit::Relation)
}

pub fn mentions(m: &Member, text: &str) -> bool {
    words(text).iter().any(|w| matches!(hit(m, w), Some(Hit::Name)))
}

/// `recent`: speakers ordered most recent first.
pub fn cast(text: &str, family: &[Member], recent: &[i64]) -> Cast {
    let ws = words(text);
    let mut c = Cast::default();
    let rank = |id: i64| recent.iter().position(|r| *r == id).unwrap_or(usize::MAX);
    let add = |v: &mut Vec<i64>, id: i64| {
        if !v.contains(&id) {
            v.push(id)
        }
    };
    // "Hey Mom and Priya, ..." - only lead-ins and other names may come before a call.
    let mut opening = true;
    let all_of_you = text.to_lowercase().contains("all of you");
    for (i, w) in ws.iter().enumerate() {
        if EVERYONE.contains(&w.as_str()) && (i == 0 || !POSSESSIVES.contains(&ws[i - 1].as_str())) && (opening || i + 1 == ws.len()) {
            c.direct = family.iter().map(|m| m.id).collect();
            c.direct.sort_by_key(|id| rank(*id));
            return c;
        }
        let owned = i > 0 && POSSESSIVES.contains(&ws[i - 1].as_str());
        let mut named = vec![];
        let mut related = vec![];
        for m in family {
            match hit(m, w) {
                Some(Hit::Name) => named.push(m.id),
                Some(Hit::Relation) => related.push(m.id),
                None => {}
            }
        }
        // A name beats a relation word ("Mama" as a nickname).
        let mut who = if named.is_empty() { related } else { named };
        if who.is_empty() {
            opening &= LEAD_INS.contains(&w.as_str());
            continue;
        }
        who.sort_by_key(|id| rank(*id));
        let closing = i + 1 == ws.len() && called_at_end(text, &ws);
        if !owned && (opening || closing) {
            add(&mut c.direct, who[0]);
            who.remove(0);
        } else {
            opening = false;
        }
        for id in who {
            add(&mut c.mentioned, id);
        }
    }
    if all_of_you {
        c.direct = family.iter().map(|m| m.id).collect();
        c.mentioned.clear();
        return c;
    }
    if c.direct.is_empty() {
        // Nobody called by name: carry on with whoever spoke last, else whoever was mentioned.
        let next = recent
            .iter()
            .copied()
            .find(|r| family.iter().any(|m| m.id == *r))
            .or(c.mentioned.first().copied())
            .or(family.first().map(|m| m.id));
        c.direct.extend(next);
    }
    c.mentioned.retain(|m| !c.direct.contains(m));
    c
}

/// "What should I cook, Mom?" calls Mom; "How is Mom?" only talks about her.
fn called_at_end(text: &str, ws: &[String]) -> bool {
    let t = text.trim_end_matches(|c: char| !c.is_alphanumeric() && !('\u{0900}'..='\u{097F}').contains(&c));
    let before = t.trim_end_matches(|c: char| !c.is_whitespace()).trim_end();
    // Hindi listening writes no punctuation at all, and in speech a name at the very end is nearly always a call.
    let bare = ws.len() > 1 && !text.contains([',', '.', '?', '!', '।']) && text.contains(|c| ('\u{0900}'..='\u{097F}').contains(&c));
    bare || before.ends_with([',', '.', '?', '!', '।']) || (ws.len() > 1 && LEAD_INS.contains(&ws[ws.len() - 2].as_str()))
}

/// Pick who, if anyone, speaks up next. `roll` supplies randomness in 0..1.
/// Returns the member and whether they were drawn in by name (so staying silent would be odd).
pub fn next_to_join(
    family: &[Member],
    spoken: &[i64],
    passed: &[i64],
    mentioned: &[i64],
    last_reply: Option<(i64, &str)>,
    mut roll: impl FnMut() -> f32,
) -> Option<(i64, bool)> {
    let last = last_reply.map(|l| l.0);
    let free = |m: &&Member| Some(m.id) != last && !passed.contains(&m.id);
    // Someone just named by the last speaker may answer back even if they already spoke.
    if let Some(m) = last_reply.and_then(|(_, t)| family.iter().filter(free).find(|m| mentions(m, t))) {
        return Some((m.id, true));
    }
    let mut fresh: Vec<_> = family.iter().filter(free).filter(|m| !spoken.contains(&m.id)).collect();
    if let Some(m) = fresh.iter().find(|m| mentioned.contains(&m.id)) {
        return Some((m.id, true));
    }
    fresh.sort_by(|a, b| b.talkativeness.total_cmp(&a.talkativeness));
    fresh.into_iter().find(|m| roll() < m.talkativeness * 0.7).map(|m| (m.id, false))
}

/// Reduce raw model text to what the person says aloud. While streaming (`done == false`)
/// anything that might still turn out to be noise is held back.
pub fn clean(raw: &str, me: &Member, others: &[String], done: bool) -> String {
    let mut s = raw.to_string();
    while let Some(a) = s.find("<think>") {
        match s[a..].find("</think>") {
            Some(b) => s.replace_range(a..a + b + 8, ""),
            None => s.truncate(a),
        }
    }
    let mut s = s.trim_start().to_string();
    if !done && ("<think>".starts_with(s.as_str()) || s.starts_with('[') || "PASS".starts_with(s.as_str())) {
        return String::new();
    }
    if s.trim_start_matches(['[', '*', '"', '(']).to_uppercase().starts_with("PASS")
        && s.trim_matches(|c: char| !c.is_alphanumeric()).len() == 4
    {
        return String::new();
    }
    let first = me.name.split_whitespace().next().unwrap_or(&me.name);
    for n in [me.name.as_str(), first] {
        let label = format!("{n}:");
        let bare = s.trim_start_matches('*');
        if bare.get(..label.len()).is_some_and(|p| p.eq_ignore_ascii_case(&label)) {
            s = bare[label.len()..].trim_start_matches(['*', ' ']).to_string();
            break;
        }
        if !done && bare.len() < label.len() && label.to_lowercase().starts_with(&bare.to_lowercase()) {
            return String::new();
        }
    }
    // Models sometimes go on to write other people's lines: stop there.
    let mut kept = String::new();
    let count = s.lines().count();
    for (i, line) in s.lines().enumerate() {
        let l = line.trim_start_matches(['*', ' ', '[']).to_lowercase();
        let label = |n: &String| format!("{}:", n.to_lowercase());
        if others.iter().any(|n| l.starts_with(&label(n)) || l.starts_with(&format!("{}:*", n.to_lowercase()))) {
            break;
        }
        if !done && i > 0 && i + 1 == count && others.iter().any(|n| label(n).starts_with(&l)) {
            break;
        }
        if i > 0 {
            kept.push(' ');
        }
        kept.push_str(line.trim());
    }
    // Bold markers go; *stage directions* go entirely.
    let hold = !done && kept.ends_with('*');
    let kept = kept.replace("**", "");
    let mut out = String::new();
    let mut rest = kept.as_str();
    while let Some(a) = rest.find('*') {
        out.push_str(&rest[..a]);
        match rest[a + 1..].find('*') {
            Some(b) => rest = &rest[a + b + 2..],
            None => {
                rest = if done && !hold { &rest[a + 1..] } else { "" };
                break;
            }
        }
    }
    out.push_str(rest);
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if done { out.trim_matches('"').to_string() } else { out }
}

#[cfg(test)]
pub fn person(id: i64, name: &str, rel: &str) -> Member {
    serde_json::from_value(serde_json::json!({"id": id, "name": name, "relationship": rel})).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fam() -> Vec<Member> {
        vec![person(1, "Sunita", "mother"), person(2, "Priya", "sister"), person(3, "Neha", "sister"), person(4, "Rahul", "friend")]
    }
    fn direct(t: &str, recent: &[i64]) -> Vec<i64> {
        cast(t, &fam(), recent).direct
    }

    #[test]
    fn calling_someone() {
        assert_eq!(direct("Priya, how was your day?", &[1]), [2]);
        assert_eq!(direct("hey Preeya are you there", &[1]), [2]);
        assert_eq!(direct("प्रिया, कैसी हो?", &[1]), [2]);
        assert_eq!(direct("अरे राहुल सुनो", &[]), [4]);
        assert_eq!(direct("What should I cook tonight, mom?", &[2]), [1]);
        assert_eq!(direct("Mom and Priya, come here", &[]), [1, 2]);
    }
    #[test]
    fn hindi_listening_writes_no_punctuation() {
        assert_eq!(direct("आज खाने में क्या बनाऊँ मम्मी", &[2]), [1]);
        assert_eq!(direct("मेरी मम्मी घर पर हैं", &[2]), [2]);
        let f = [person(1, "Verma", "Doctor"), person(2, "Asha", "Salesperson")];
        assert_eq!(cast("डॉक्टर साहब नमस्ते", &f, &[2]).direct, [1]);
        assert_eq!(cast("son, come here", &f, &[1]).direct, [1]);
    }
    #[test]
    fn talking_about_someone_draws_them_in() {
        let c = cast("How is Priya?", &fam(), &[1]);
        assert_eq!(c, Cast { direct: vec![1], mentioned: vec![2] });
        assert_eq!(direct("How is Priya?", &[]), [2]);
        let c = cast("my sister is always late, mom", &fam(), &[]);
        assert_eq!(c.direct, [1]);
        assert_eq!(c.mentioned, [2, 3]);
    }
    #[test]
    fn two_sisters_share_the_word() {
        assert_eq!(cast("Sister, help me", &fam(), &[]), Cast { direct: vec![2], mentioned: vec![3] });
        assert_eq!(cast("didi help me", &fam(), &[3, 1]), Cast { direct: vec![3], mentioned: vec![2] });
    }
    #[test]
    fn everyone_and_no_one() {
        assert_eq!(direct("hello everyone", &[3]), [3, 1, 2, 4]);
        assert_eq!(direct("I had a long day", &[4, 1]), [4]);
        assert_eq!(direct("I love my family", &[4]), [4]);
        assert_eq!(cast("hello", &[], &[]), Cast::default());
    }
    #[test]
    fn joining() {
        let f = fam();
        assert_eq!(next_to_join(&f, &[2], &[], &[3], Some((2, "Sure!")), || 1.0), Some((3, true)));
        assert_eq!(next_to_join(&f, &[2, 3], &[], &[], Some((3, "Ask Priya!")), || 1.0), Some((2, true)));
        assert_eq!(next_to_join(&f, &[2], &[], &[], Some((2, "Sure!")), || 1.0), None);
        assert_eq!(next_to_join(&f, &[2], &[1], &[], Some((2, "Sure!")), || 0.0), Some((3, false)));
    }
    #[test]
    fn cleaning() {
        let me = person(2, "Priya", "sister");
        let o = vec!["Neha".to_string(), "Sunita".into()];
        let c = |s: &str| clean(s, &me, &o, true);
        assert_eq!(c("Priya: Hi bhai!"), "Hi bhai!");
        assert_eq!(c("**Priya:** Hi!"), "Hi!");
        assert_eq!(c("<think>hmm</think>Hi *smiles* there"), "Hi there");
        assert_eq!(c("Hi!\nNeha: me too\nPriya: ok"), "Hi!");
        assert_eq!(c("[PASS]"), "");
        assert_eq!(c("Pass me the salt"), "Pass me the salt");
        assert_eq!(c("हाँ भैया, मैं ठीक हूँ"), "हाँ भैया, मैं ठीक हूँ");
    }
    #[test]
    fn streaming_never_retracts() {
        let me = person(2, "Priya", "sister");
        let o = vec!["Neha".to_string()];
        for raw in ["Priya: Hi **bhai** *laughs* how are you?\nGood?\nNeha: hey", "[PASS]", "<think>x</think> Pass it", "हाँ! ठीक\nहूँ"] {
            let mut shown = String::new();
            let mut acc = String::new();
            for ch in raw.chars() {
                acc.push(ch);
                let now = clean(&acc, &me, &o, false);
                assert!(now.starts_with(&shown) || now.is_empty(), "{shown:?} -> {now:?}");
                if now.len() > shown.len() {
                    shown = now;
                }
            }
            assert!(clean(raw, &me, &o, true).starts_with(&shown), "{shown:?}");
        }
    }
}
