//! Recognising who is being spoken to. Whisper spells names inconsistently ("Preeya", "प्रिया"),
//! so everything is compared through a rough phonetic key.

/// Lower-case words; combining marks (needed by Devanagari and others) stay inside a word.
pub fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for ch in text.chars() {
        // Alphanumeric covers letters and spacing vowel signs; the ranges add viramas and nuktas.
        let mark = matches!(ch, '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0963}' | '\u{0980}'..='\u{0DFF}');
        if ch.is_alphanumeric() || mark {
            cur.extend(ch.to_lowercase());
        } else if ch != '\'' && ch != '’' && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn transliterate(w: &str) -> String {
    let mut out = String::new();
    let mut inherent = false; // the last consonant still carries its implicit "a"
    for ch in w.chars() {
        let cons = match ch {
            'क' => "k", 'ख' => "kh", 'ग' => "g", 'घ' => "gh", 'ङ' | 'ञ' | 'ण' | 'न' => "n",
            'च' => "ch", 'छ' => "chh", 'ज' => "j", 'झ' => "jh", 'ट' | 'त' => "t", 'ठ' | 'थ' => "th",
            'ड' | 'द' => "d", 'ढ' | 'ध' => "dh", 'प' => "p", 'फ' => "f", 'ब' => "b", 'भ' => "bh",
            'म' => "m", 'य' => "y", 'र' => "r", 'ल' | 'ळ' => "l", 'व' => "v", 'श' | 'ष' => "sh",
            'स' => "s", 'ह' => "h", _ => "",
        };
        if !cons.is_empty() {
            if inherent {
                out.push('a');
            }
            out.push_str(cons);
            inherent = true;
            continue;
        }
        let (vowel, sign) = match ch {
            'अ' => ("a", false), 'आ' => ("a", false), 'इ' | 'ई' => ("i", false), 'उ' | 'ऊ' => ("u", false),
            'ए' => ("e", false), 'ऑ' => ("o", false), 'ऐ' => ("ai", false), 'ओ' => ("o", false), 'औ' => ("au", false),
            'ऋ' => ("ri", false),
            'ा' => ("a", true), 'ि' | 'ी' => ("i", true), 'ु' | 'ू' => ("u", true), 'े' => ("e", true),
            'ै' => ("ai", true), 'ो' | 'ॉ' => ("o", true), 'ौ' => ("au", true), 'ृ' => ("ri", true), '्' => ("", true),
            'ं' | 'ँ' => {
                if inherent {
                    out.push('a');
                }
                out.push('n');
                inherent = false;
                continue;
            }
            '\u{093C}' => continue,
            c => {
                out.push(c);
                inherent = false;
                continue;
            }
        };
        if !sign && inherent {
            out.push('a');
        }
        out.push_str(vowel);
        inherent = false;
    }
    out // a trailing inherent vowel is silent in Hindi
}

pub fn phonetic(word: &str) -> String {
    let mut s = transliterate(&word.to_lowercase());
    for (a, b) in [("ee", "i"), ("oo", "u"), ("ph", "f"), ("ck", "k"), ("w", "v"), ("sh", "s"), ("z", "j"), ("iy", "y"), ("ia", "ya"), ("q", "k")] {
        s = s.replace(a, b);
    }
    let mut out = String::new();
    for c in s.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    // "Sarah"/"Sara", "Neha"/"Nehah"
    if out.chars().count() > 3 && out.ends_with('h') {
        out.pop();
    }
    out
}

pub fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (phonetic(a), phonetic(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b
        || (a.chars().count() >= 5
            && b.chars().count() >= 5
            && a.chars().next() == b.chars().next()
            && strsim::jaro_winkler(&a, &b) >= 0.93)
}

/// Everyday words people use to call each relation.
pub fn relation_words(rel: &str) -> &'static [&'static str] {
    let r = rel.to_lowercase();
    // Only from the start of a word: a "salesperson" is nobody's son.
    let parts = words(&r);
    let has = |k: &str| parts.iter().any(|w| w.starts_with(k));
    if has("grandm") || has("dadi") || has("nani") {
        &["grandma", "granny", "grandmother", "nana", "dadi", "nani", "दादी", "नानी"]
    } else if has("grandf") || has("grandp") || has("dada") {
        &["grandpa", "grandfather", "granddad", "dada", "dadaji", "nanaji", "दादा", "दादाजी", "नानाजी"]
    } else if has("in-law") || has("step") || has("cousin") || has("half") {
        &[]
    } else if has("mother") || has("mom") || has("mum") {
        &["mother", "mom", "mum", "mommy", "mummy", "mama", "maa", "ma", "amma", "माँ", "मां", "मम्मी", "अम्मा"]
    } else if has("father") || has("dad") {
        &["father", "dad", "daddy", "papa", "pappa", "pitaji", "baba", "appa", "पापा", "पिताजी", "बाबा"]
    } else if has("sister") {
        &["sister", "sis", "didi", "behen", "behan", "दीदी", "बहन"]
    } else if has("brother") {
        &["brother", "bro", "bhai", "bhaiya", "भाई", "भैया"]
    } else if has("wife") {
        &["wife", "honey", "darling"]
    } else if has("husband") {
        &["husband", "honey", "darling"]
    } else if has("daughter") || has("granddaughter") {
        &["daughter", "beti", "बेटी"]
    } else if has("son") || has("grandson") {
        &["son", "beta", "बेटा"]
    } else if has("uncle") {
        &["uncle", "chacha", "mama", "चाचा", "मामा"]
    } else if has("aunt") {
        &["aunt", "aunty", "auntie", "chachi", "mausi", "bua", "चाची", "मौसी", "बुआ"]
    } else if has("doctor") || has("dentist") {
        &["doctor", "doc", "डॉक्टर", "डाक्टर"]
    } else if has("teacher") || has("tutor") || has("professor") {
        &["teacher", "sir", "madam", "maam", "टीचर", "सर", "मैडम", "गुरुजी"]
    } else if has("driver") {
        &["driver", "ड्राइवर", "ड्राईवर"]
    } else if has("boss") || has("manager") {
        &["boss", "manager", "sir", "madam", "बॉस", "सर", "मैडम"]
    } else if has("coach") || has("trainer") {
        &["coach", "trainer", "कोच"]
    } else if has("nurse") {
        &["nurse", "sister", "नर्स", "सिस्टर"]
    } else {
        &[]
    }
}

