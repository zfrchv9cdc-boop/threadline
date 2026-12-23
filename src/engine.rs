//! Trust rules, recall and upkeep for Claude's memory folder. No model calls.
//! Trust lives in .state/state.json, which only this file writes. Notes cannot grant themselves trust.

use crate::redact::redact as strip;
use crate::text::{self, cut, day, flat, len, similarity, terms, wordset};
use crate::wording::{correcting, lasting};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, io, thread};
use yaml_rust2::{Yaml, YamlLoader};

pub type Res<T> = Result<T, String>;
/// How close each note is in meaning to a message.
pub type Near = HashMap<String, f64>;

/// Supplied when meaning search is on. Without it, words alone decide.
pub trait Brain {
    fn similar(&self, text: &str) -> Option<Near>;
    /// `plain`: the words already sound like a correction, so less is needed. Without an answer, `plain` stands.
    fn correction(&self, text: &str, plain: bool) -> bool;
}

const DAY: i64 = 86_400_000;
const KEEP_STALE: i64 = 60 * DAY;
const KEEP_CANDIDATE: i64 = 30 * DAY;
const MAX_PER_SESSION: usize = 3;
const PROMPT_CHARS: usize = 600;
const ERROR_CHARS: usize = 300;
const INDEX_BYTES: usize = 1500;
const MARK: &str = "[removed]";
const LIVE: [&str; 4] = ["active", "candidate", "stale", "suspended"];

// Chosen by testing, see docs/testing.md
const CLOSE: f64 = 0.29;
const FAR: f64 = 0.0;
const TOGETHER: f64 = 0.1;

const NUDGE: &str = "The user may be correcting you. If so, put it right, then save what went wrong (`mistake`) and what to do instead as a memory, with their exact words as `quote`.";
const WISH: &str = "This sounds like a lasting preference. Save it to memory with the user's exact words as `quote`.";

pub fn ttl(kind: &str) -> i64 {
    if kind == "project" {
        60 * DAY
    } else {
        90 * DAY
    }
}

pub fn now() -> i64 {
    millis(SystemTime::now())
}

fn millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

pub fn redact(s: &str) -> String {
    strip(s).0
}

pub fn has_secret(s: &str) -> bool {
    redact(s) != s
}

// ---------- reading records ----------

pub fn s<'a>(r: &'a Value, key: &str) -> &'a str {
    r[key].as_str().unwrap_or("")
}

pub fn num(r: &Value, key: &str) -> i64 {
    r[key]
        .as_i64()
        .or_else(|| r[key].as_f64().map(|f| f as i64))
        .unwrap_or(0)
}

pub fn yes(r: &Value, key: &str) -> bool {
    r[key] == true
}

pub fn list<'a>(r: &'a Value, key: &str) -> &'a [Value] {
    r[key].as_array().map_or(&[], Vec::as_slice)
}

fn names(r: &Value, key: &str) -> Vec<String> {
    list(r, key).iter().map(plain_text).collect()
}

fn live(r: &Value) -> bool {
    LIVE.contains(&s(r, "status"))
}

pub fn permanent(r: &Value) -> bool {
    s(r, "kind") == "preference" && yes(r, "approved")
}

fn push(r: &mut Value, key: &str, item: Value) {
    match r[key].as_array_mut() {
        Some(a) => a.push(item),
        None => r[key] = json!([item]),
    }
}

pub fn notes(st: &Value) -> impl Iterator<Item = (&String, &Value)> {
    st["lessons"].as_object().into_iter().flatten()
}

fn slugs(st: &Value) -> Vec<String> {
    notes(st).map(|(k, _)| k.clone()).collect()
}

fn known(st: &Value, slug: &str) -> bool {
    st["lessons"].get(slug).is_some()
}

fn set_status(r: &mut Value, status: &str, reason: &str) {
    r["status"] = status.into();
    r["reason"] = reason.into();
}

fn log(r: &mut Value, by: &str, action: &str, note: &str, at: i64) {
    push(
        r,
        "history",
        json!({ "at": at, "by": by, "action": action, "note": cut(&flat(note), 400) }),
    );
    if let Some(h) = r["history"].as_array_mut()
        && h.len() > 60
    {
        h.remove(1);
    }
}

fn plain_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(plain_text).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
        other => other.to_string(),
    }
}

fn truthy(v: &Value) -> bool {
    !(v.is_null() || v == &json!(false) || v == &json!("") || v == &json!(0))
}

fn word_for(status: &str) -> &'static str {
    match status {
        "active" => "confirmed",
        "candidate" => "unverified",
        "stale" => "outdated",
        "suspended" => "disputed",
        "archived" => "archived",
        _ => "blocked",
    }
}

// ---------- note files ----------

#[derive(Default, Clone)]
struct Doc {
    title: String,
    body: String,
    kind: String,
    scope: String,
    quote: String,
    plain: String,
    mistake: String,
    evidence: String,
    session: String,
    when: Vec<String>,
    depends_on: Vec<String>,
    supersedes: Vec<String>,
}

fn from_yaml(y: &Yaml) -> Value {
    match y {
        Yaml::Real(s) | Yaml::String(s) => s.as_str().into(),
        Yaml::Integer(i) => (*i).into(),
        Yaml::Boolean(b) => (*b).into(),
        Yaml::Array(a) => a.iter().map(from_yaml).collect(),
        Yaml::Hash(h) => h
            .iter()
            .map(|(k, v)| (plain_text(&from_yaml(k)), from_yaml(v)))
            .collect::<Map<_, _>>()
            .into(),
        Yaml::Alias(_) | Yaml::Null | Yaml::BadValue => Value::Null,
    }
}

/// Splits a note into its header and its text.
fn split(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix("---")?;
    let rest = rest.strip_prefix('\r').unwrap_or(rest).strip_prefix('\n')?;
    let end = rest.find("\n---")?;
    let head = &rest[..end];
    let body = &rest[end + 4..];
    let body = body
        .strip_prefix("\r\n")
        .or_else(|| body.strip_prefix('\n'))
        .unwrap_or(body);
    Some((head.strip_suffix('\r').unwrap_or(head), body))
}

fn parse(text: &str) -> Doc {
    let parts = split(text);
    let fm = parts
        .and_then(|(head, _)| YamlLoader::load_from_str(head).ok())
        .and_then(|d| d.first().map(from_yaml))
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({})); // unreadable header: treated as plain text
    let get = |k: &str| match &fm["metadata"][k] {
        Value::Null => &fm[k],
        v => v,
    };
    let line = |k: &str| flat(&plain_text(get(k)));
    let many = |k: &str| match get(k) {
        Value::Array(a) => a.iter().map(plain_text).collect(),
        v if truthy(v) => vec![plain_text(v)],
        _ => Vec::new(),
    };
    let kind = match (get("kind").as_str(), line("type").as_str()) {
        (Some(k @ ("preference" | "lesson" | "project")), _) => k,
        (_, "project") => "project",
        (_, "reference" | "") => "lesson",
        _ => "preference",
    };
    let body = text::trim(parts.map_or(text, |p| p.1)).to_owned();
    let title = flat(&plain_text(&fm["description"]));
    Doc {
        title: if title.is_empty() {
            cut(&flat(&body), 140)
        } else {
            title
        },
        body,
        kind: kind.into(),
        scope: get("scope")
            .as_str()
            .filter(|s| ["global", "project"].contains(s))
            .unwrap_or("")
            .into(),
        quote: line("quote"),
        plain: cut(&line("plain"), 240),
        mistake: cut(&line("mistake"), 300),
        evidence: line("evidence"),
        session: line("originSessionId"),
        when: many("when")
            .iter()
            .map(|x| cut(&flat(x), 90))
            .filter(|x| !x.is_empty())
            .take(4)
            .collect(),
        depends_on: many("depends_on"),
        supersedes: many("supersedes"),
    }
}

fn sha(bytes: impl AsRef<[u8]>) -> String {
    let hash = Sha256::digest(bytes);
    hash[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn doc_print(d: &Doc) -> String {
    sha(json!([
        flat(&d.title),
        flat(&d.body),
        d.kind,
        d.scope,
        d.depends_on,
        d.plain,
        d.mistake
    ])
    .to_string())
}

fn fingerprint(r: &Value) -> String {
    sha(json!([
        flat(s(r, "title")),
        flat(s(r, "body")),
        r["kind"],
        r["scope"],
        r["dependsOn"],
        s(r, "plain"),
        s(r, "mistake")
    ])
    .to_string())
}

fn pick(r: &mut Value, d: &Doc) {
    r["title"] = cut(&d.title, 240).into();
    r["body"] = d.body.as_str().into();
    r["kind"] = d.kind.as_str().into();
    r["scope"] = d.scope.as_str().into();
    r["when"] = json!(d.when);
    r["plain"] = d.plain.as_str().into();
    r["mistake"] = d.mistake.as_str().into();
    r["quote"] = d.quote.as_str().into();
    r["evidence"] = d.evidence.as_str().into();
    r["session"] = d.session.as_str().into();
    r["dependsOn"] = json!(d.depends_on);
    r["supersedes"] = json!(d.supersedes);
    r["hash"] = doc_print(d).into();
}

/// Writes a value so that every YAML reader sees exactly this text.
fn yaml(v: &str) -> String {
    let b = v.as_bytes();
    let special = match b {
        [] => true,
        [b'?' | b'-'] | [b'?' | b'-', b' ' | b'\t', ..] => true,
        [first, ..] => b"\n\t ,[]{}#&*!|>'\"%@`".contains(first),
    };
    let ends = v.ends_with(['\n', '\t', ' ', ':']);
    let inside = v.chars().any(char::is_control)
        || [": ", ":\t", " #", "\t#"].iter().any(|x| v.contains(x))
        || v.starts_with("---")
        || v.starts_with("...");
    let other_type = matches!(
        v,
        "~" | "null" | "Null" | "NULL" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
    ) || v
        .strip_prefix(['+', '-'])
        .unwrap_or(v)
        .strip_prefix('.')
        .is_some_and(|x| ["inf", "nan"].contains(&x.to_lowercase().as_str()))
        || v.replace('_', "").parse::<f64>().is_ok()
        || ["0x", "0o"].iter().any(|p| v.starts_with(p));
    if !(special || ends || inside || other_type) {
        v.to_owned()
    } else if v.contains('"') && !v.contains('\'') && !v.chars().any(char::is_control) {
        format!("'{v}'")
    } else {
        json!(v).to_string()
    }
}

pub fn render(slug: &str, r: &Value) -> String {
    let kind = s(r, "kind");
    let feedback = match kind {
        "preference" => "feedback",
        "lesson" => "reference",
        _ => "project",
    };
    let mut out = format!(
        "---\nname: {}\ndescription: {}\nmetadata:\n  node_type: memory\n  type: {feedback}\n",
        yaml(slug),
        yaml(s(r, "title"))
    );
    let status = json!(word_for(s(r, "status")));
    for (key, value) in [
        ("kind", &r["kind"]),
        ("scope", &r["scope"]),
        ("status", &status),
        ("originSessionId", &r["session"]),
        ("plain", &r["plain"]),
        ("mistake", &r["mistake"]),
        ("when", &r["when"]),
        ("quote", &r["quote"]),
        ("evidence", &r["evidence"]),
        ("depends_on", &r["dependsOn"]),
        ("supersedes", &r["supersedes"]),
    ] {
        match value {
            Value::Array(items) if !items.is_empty() => {
                out += &format!("  {key}:\n");
                for x in items {
                    out += &format!("    - {}\n", yaml(&plain_text(x)));
                }
            }
            Value::String(v) if !v.is_empty() => out += &format!("  {key}: {}\n", yaml(v)),
            _ => {}
        }
    }
    out + "---\n\n" + s(r, "body") + "\n"
}

/// One key of a note's header with its lines, exactly as written.
struct Entry {
    key: String,
    lines: Vec<String>,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Splits header lines into the keys written at this indentation. Anything before the first has no name.
fn entries(lines: &[String], indent: usize) -> Vec<Entry> {
    let mut all: Vec<Entry> = Vec::new();
    for line in lines {
        let inner = line.trim_start_matches(' ').trim_end();
        let starts =
            indent_of(line) == indent && !inner.is_empty() && !inner.starts_with(['-', '#']);
        if starts || all.is_empty() {
            let key = if starts {
                inner
                    .split_once(':')
                    .map_or(inner, |x| x.0)
                    .trim_matches([' ', '"', '\''])
            } else {
                ""
            };
            all.push(Entry {
                key: key.to_owned(),
                lines: Vec::new(),
            });
        }
        if let Some(last) = all.last_mut() {
            last.lines.push(line.clone());
        }
    }
    all
}

fn flatten(all: Vec<Entry>) -> Vec<String> {
    all.into_iter().flat_map(|e| e.lines).collect()
}

/// A key that holds other keys written below it, as its own line and those below.
struct Block {
    head: String,
    indent: usize,
    inside: Vec<Entry>,
}

/// `None` when the key's value is written on its own line, such as `{a: b}`.
fn nested(lines: &[String]) -> Option<Block> {
    let (head, rest) = lines.split_first()?;
    let after = head.split_once(':')?.1.trim();
    if !(after.is_empty() || after.starts_with('#')) {
        return None;
    }
    let indent = rest
        .iter()
        .find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map_or(indent_of(head) + 2, |l| indent_of(l));
    Some(Block {
        head: head.clone(),
        indent,
        inside: entries(rest, indent),
    })
}

fn written(key: &str, value: &Value, indent: usize) -> Vec<String> {
    let pad = " ".repeat(indent);
    match value {
        Value::Array(items) => [format!("{pad}{key}:")]
            .into_iter()
            .chain(
                items
                    .iter()
                    .map(|x| format!("{pad}  - {}", yaml(&plain_text(x)))),
            )
            .collect(),
        v => vec![format!("{pad}{key}: {}", yaml(&plain_text(v)))],
    }
}

/// Puts a value in place of the old one, takes the key out, or adds it at the end.
fn set(all: &mut Vec<Entry>, key: &str, value: Option<&Value>, indent: usize) {
    let lines = value.map(|v| written(key, v, indent));
    match (all.iter().position(|e| e.key == key), lines) {
        (Some(i), Some(lines)) => all[i].lines = lines,
        (Some(i), None) => drop(all.remove(i)),
        (None, Some(lines)) => all.push(Entry {
            key: key.to_owned(),
            lines,
        }),
        (None, None) => {}
    }
}

/// The note file as it should now read, changing only what differs in meaning. Keys Threadline does not
/// know stay as written, and a file that already says what the record says comes back byte for byte.
pub fn revise(old: &str, slug: &str, r: &Value) -> String {
    let Some((head, body)) = split(old) else {
        return render(slug, r);
    };
    let Some(fm) = YamlLoader::load_from_str(head)
        .ok()
        .and_then(|d| d.first().map(from_yaml))
        .filter(Value::is_object)
    else {
        return render(slug, r);
    };
    let doc = parse(old);
    let text_of = |k: &str, most: usize| cut(&flat(s(r, k)), most);
    let list_of = |k: &str| names(r, k);
    let word = word_for(s(r, "status"));
    let file_word = match &fm["metadata"]["status"] {
        Value::Null => &fm["status"],
        v => v,
    };
    let some = |v: &str| (!v.is_empty()).then(|| json!(v));
    let many = |v: Vec<String>| (!v.is_empty()).then(|| json!(v));
    let when: Vec<String> = list_of("when")
        .iter()
        .map(|x| cut(&flat(x), 90))
        .filter(|x| !x.is_empty())
        .take(4)
        .collect();

    // Each detail that no longer matches, with what it should say now (nothing means: take it out).
    let mut changes: Vec<(&str, Option<Value>)> = Vec::new();
    let mut differs = |key, same: bool, value| {
        if !same {
            changes.push((key, value));
        }
    };
    let kind = s(r, "kind");
    let feedback = match kind {
        "preference" => "feedback",
        "lesson" => "reference",
        _ => "project",
    };
    differs("type", doc.kind == kind, some(feedback));
    differs("kind", doc.kind == kind, some(kind));
    differs("scope", doc.scope == s(r, "scope"), some(s(r, "scope")));
    differs("status", file_word.as_str() == Some(word), some(word));
    differs(
        "originSessionId",
        doc.session == flat(s(r, "session")),
        some(s(r, "session")),
    );
    differs(
        "plain",
        doc.plain == text_of("plain", 240),
        some(s(r, "plain")),
    );
    differs(
        "mistake",
        doc.mistake == text_of("mistake", 300),
        some(s(r, "mistake")),
    );
    differs("when", doc.when == when, many(list_of("when")));
    differs(
        "quote",
        doc.quote == flat(s(r, "quote")),
        some(s(r, "quote")),
    );
    differs(
        "evidence",
        doc.evidence == flat(s(r, "evidence")),
        some(s(r, "evidence")),
    );
    differs(
        "depends_on",
        doc.depends_on == list_of("dependsOn"),
        many(list_of("dependsOn")),
    );
    differs(
        "supersedes",
        doc.supersedes == list_of("supersedes"),
        many(list_of("supersedes")),
    );

    let new_title = cut(&flat(&doc.title), 240) != cut(&flat(s(r, "title")), 240);
    let new_body = text::trim(body) != text::trim(s(r, "body"));
    // Some notes carry a copy of three details for QMD's search. It must never go stale.
    let mut qmd = fm["qmd"].clone();
    let mut stale: Vec<(&str, String)> = Vec::new();
    let scope = if s(r, "scope").is_empty() {
        "unclear"
    } else {
        s(r, "scope")
    };
    for (key, now) in [("status", word), ("kind", kind), ("scope", scope)] {
        if let Some(had) = qmd.get_mut("metadata").and_then(|m| m.get_mut(key))
            && had.as_str() != Some(now)
        {
            *had = now.into();
            stale.push((key, now.to_owned()));
        }
    }
    if changes.is_empty() && stale.is_empty() && !new_title && !new_body {
        return old.to_owned();
    }

    let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<String> = head
        .split('\n')
        .map(|l| l.trim_end_matches('\r').to_owned())
        .collect();
    let mut top = entries(&lines, 0);
    if new_title {
        set(&mut top, "description", Some(&json!(s(r, "title"))), 0);
    }
    if !changes.is_empty() {
        let had = top
            .iter()
            .find(|e| e.key == "metadata")
            .and_then(|e| nested(&e.lines));
        let mut meta = had.unwrap_or_else(|| Block {
            head: "metadata:".into(),
            indent: 2,
            // Written on one line before (or missing): the same details, one to a line.
            inside: fm["metadata"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| Entry {
                    key: k.clone(),
                    lines: vec![format!("  {}: {v}", yaml(k))],
                })
                .collect(),
        });
        for (key, value) in [("node_type", "memory"), ("type", feedback), ("kind", kind)] {
            if fm["metadata"][key].is_null() && fm[key].is_null() {
                set(&mut meta.inside, key, Some(&json!(value)), meta.indent);
            }
        }
        for (key, value) in &changes {
            // A detail written outside `metadata` is changed where it is.
            if !meta.inside.iter().any(|e| e.key == *key) && top.iter().any(|e| e.key == *key) {
                set(&mut top, key, value.as_ref(), 0);
            } else {
                set(&mut meta.inside, key, value.as_ref(), meta.indent);
            }
        }
        let mut lines = vec![meta.head];
        lines.extend(flatten(meta.inside));
        match top.iter_mut().find(|e| e.key == "metadata") {
            Some(e) => e.lines = lines,
            None => top.push(Entry {
                key: "metadata".into(),
                lines,
            }),
        }
    }
    if !stale.is_empty()
        && let Some(entry) = top.iter_mut().find(|e| e.key == "qmd")
    {
        let edited = nested(&entry.lines).and_then(|mut outer| {
            let inner = outer.inside.iter_mut().find(|e| e.key == "metadata")?;
            let mut meta = nested(&inner.lines)?;
            for (key, now) in &stale {
                let line = meta.inside.iter().any(|e| e.key == *key);
                line.then(|| set(&mut meta.inside, key, Some(&json!(now)), meta.indent))?;
            }
            inner.lines = [meta.head]
                .into_iter()
                .chain(flatten(meta.inside))
                .collect();
            Some(
                [outer.head]
                    .into_iter()
                    .chain(flatten(outer.inside))
                    .collect(),
            )
        });
        entry.lines = edited.unwrap_or_else(|| vec![format!("qmd: {qmd}")]);
    }

    let start = head.as_ptr() as usize - old.as_ptr() as usize;
    let mut out = old[..start].to_owned() + &flatten(top).join(eol);
    if new_body {
        out += &format!("{eol}---{eol}{eol}{}{eol}", s(r, "body"));
    } else {
        out += &old[start + head.len()..];
    }
    out
}

fn scrub(r: &mut Value) {
    const TEXTS: [&str; 8] = [
        "title", "body", "quote", "evidence", "plain", "mistake", "note", "reason",
    ];
    let clean = |x: &mut Value, key: &str| {
        if !s(x, key).is_empty() {
            x[key] = redact(s(x, key)).into();
        }
    };
    for k in TEXTS {
        clean(r, k);
    }
    if r["when"].is_array() {
        r["when"] = names(r, "when").iter().map(|w| redact(w)).collect();
    }
    for (many, keys) in [
        ("confirms", ["evidence", "quote"]),
        ("support", ["evidence", "quote"]),
        ("history", ["note", "note"]),
    ] {
        // `get_mut`, because `r[many]` would add an empty key to a record that has none.
        for x in r
            .get_mut(many)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            keys.iter().for_each(|k| clean(x, k));
        }
    }
    r["redacted"] = TEXTS.iter().any(|k| s(r, k).contains(MARK)).into();
    if s(r, "status") == "blocked" {
        set_status(r, "candidate", "");
    }
}

// ---------- files ----------

fn read(f: &Path) -> Option<String> {
    let bytes = fs::read(f).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// On shared computers, only you can read what is written here.
pub fn private_folder(d: &Path) -> io::Result<()> {
    let mut make = fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(d)
}

/// `safely` waits until the text is really on the disk, so a power cut cannot leave a half-written file.
pub fn write_atomic(file: &Path, text: &str, safely: bool) -> io::Result<()> {
    let unique = Instant::now();
    let tmp = file.with_file_name(format!(
        "{}.{}.{}.tmp",
        file.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id(),
        sha(format!("{unique:?}{:?}", thread::current().id()))
    ));
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let mut out = open.open(&tmp)?;
    out.write_all(text.as_bytes())?;
    if safely {
        out.sync_all()?;
    }
    drop(out);
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, file) {
            Err(e) if tries > 40 => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
            Err(_) => thread::sleep(Duration::from_millis(10)), // Windows: a reader may hold the file
            Ok(()) => return Ok(()),
        }
        tries += 1;
    }
}

fn gone(f: &Path) -> Res<()> {
    match fs::remove_file(f) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn valid_slug(s: &str) -> bool {
    len(s) <= 120
        && !s.chars().any(|c| "\\/:*?\"<>|".contains(c) || c < ' ')
        && !s.starts_with('.')
        && s.to_lowercase() != "memory"
}

fn same_path(p: &str) -> String {
    let full =
        std::path::absolute(p).map_or_else(|_| p.to_owned(), |a| a.to_string_lossy().into_owned());
    let full = full.replace('\\', "/");
    let full = full.trim_end_matches('/');
    if cfg!(target_os = "linux") {
        full.to_owned()
    } else {
        full.to_lowercase()
    }
}

/// Threadline's own small settings file, or nothing when there is none.
pub fn read_config(home: &Path) -> Value {
    read(&home.join(".threadline").join("config.json"))
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// A folder as written in a settings file, where `~` stands for your home folder.
pub fn full_path(home: &Path, given: &str) -> PathBuf {
    match given.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => given.into(),
    }
}

/// Whether a folder written in a settings file is this folder, however it is spelled.
pub fn same_folder(home: &Path, given: &str, folder: &Path) -> bool {
    if given.is_empty() {
        return false;
    }
    let given = full_path(home, given);
    match (fs::canonicalize(&given), fs::canonicalize(folder)) {
        (Ok(a), Ok(b)) => a == b,
        _ => same_path(&given.to_string_lossy()) == same_path(&folder.to_string_lossy()),
    }
}

fn inside(cwd: &str, root: &str) -> bool {
    !cwd.is_empty()
        && !root.is_empty()
        && (same_path(cwd) + "/").starts_with(&(same_path(root) + "/"))
}

pub fn temporary(folder: &str) -> bool {
    folder.split(['/', '\\']).skip(1).any(|p| {
        ["scratch-workspaces", "temp", "tmp", "scratch"].contains(&p.to_lowercase().as_str())
    })
}

struct Lock(PathBuf);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

/// What a chat holds: where it ran, what the person typed, and what they said when refusing something.
#[derive(Default)]
pub struct Chat {
    stamp: Option<(SystemTime, u64)>,
    pub found: bool,
    pub cwd: String,
    pub prompts: Vec<String>,
    refusals: Vec<(String, i64)>,
}

fn norm(s: &str) -> String {
    let s: String = flat(s)
        .to_lowercase()
        .chars()
        .filter(|c| !"“”\"'‘’`".contains(*c))
        .collect();
    flat(&s)
}

fn human(e: &Value) -> bool {
    if truthy(&e["origin"]) {
        return e["origin"]["kind"] == "human";
    }
    e["entrypoint"] == "cli" && !truthy(&e["entrypointInherited"]) && !truthy(&e["rowSource"])
}

fn read_chat(file: Option<&Path>) -> Chat {
    let mut chat = Chat {
        found: file.is_some(),
        ..Chat::default()
    };
    let all = file.and_then(read).unwrap_or_default(); // gone or unreadable: nothing in it can be checked
    for line in all.split('\n').filter(|l| l.contains("\"type\":\"user\"")) {
        let Ok(e) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if e["type"] != "user" || truthy(&e["isSidechain"]) {
            continue;
        }
        let cwd = s(&e, "cwd");
        if !cwd.is_empty() && (chat.cwd.is_empty() || !temporary(cwd)) {
            chat.cwd = cwd.into(); // the last real project folder wins
        }
        let content = &e["message"]["content"];
        let texts = |v: &Value| match v {
            Value::String(t) => t.clone(),
            v => v
                .as_array()
                .into_iter()
                .flatten()
                .map(|y| s(y, "text"))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        for x in content.as_array().into_iter().flatten() {
            if x["type"] == "tool_result" && truthy(&x["is_error"]) {
                let said = texts(&x["content"]);
                if let Some(i) = said.find("the user said:") {
                    let said = said[i + 14..].trim_start_matches(text::space);
                    chat.refusals.push((
                        redact(&text::own_words(said)),
                        text::time(s(&e, "timestamp")),
                    ));
                }
            }
        }
        if ["isMeta", "isCompactSummary", "toolUseResult"]
            .iter()
            .any(|k| truthy(&e[*k]))
            || !human(&e)
        {
            continue;
        }
        let typed = match content {
            Value::Array(a) => a
                .iter()
                .filter(|x| x["type"] == "text")
                .map(|x| s(x, "text"))
                .collect::<Vec<_>>()
                .join("\n"),
            v => plain_text(v),
        };
        if !text::trim(&typed).starts_with("[Plan written by Claude") {
            chat.prompts.push(redact(&text::own_words(&typed)));
        }
    }
    chat
}

// ---------- the engine ----------

/// Who decides, in which chat, and what they gave as a reason.
#[derive(Default, Clone)]
pub struct Say {
    pub you: bool,
    pub session: String,
    pub evidence: String,
    pub quote: String,
    pub now: Option<i64>,
}

impl Say {
    pub fn you() -> Self {
        Say {
            you: true,
            ..Say::default()
        }
    }
    fn by(&self) -> &'static str {
        if self.you { "you" } else { "claude" }
    }
    fn now(&self) -> i64 {
        self.now.unwrap_or_else(now)
    }
}

#[derive(Default)]
pub struct Ask<'a> {
    pub cwd: &'a str,
    pub skip: &'a [String],
    pub since: i64,
    pub unverified: bool,
    pub limit: usize,
    pub near: Option<Near>,
}

struct Hit {
    slug: String,
    r: Value,
    score: f64,
    title: usize,
    n: usize,
    by_words: bool,
    near: f64,
    rank: f64,
}

pub struct Engine {
    pub home: PathBuf,
    pub claude: PathBuf,
    pub store: PathBuf,
    /// How Claude can run this program from a terminal.
    program: String,
    chats: RefCell<HashMap<String, Arc<Chat>>>,
}

impl Engine {
    pub fn new() -> Res<Self> {
        let home = env::home_dir().ok_or("Could not find your home folder")?;
        let var = |k| env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        // The installed copy if there is one: the folder someone unpacked may be deleted later.
        let homed = home
            .join(".threadline")
            .join("bin")
            .join(format!("threadline{}", env::consts::EXE_SUFFIX));
        let program = Some(homed)
            .filter(|p| p.exists())
            .or_else(|| env::current_exe().ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let own = home.join(".threadline");
        // `setup --notes` points Threadline at a folder of notes you already had.
        let chosen = read_config(&home)["notes"]
            .as_str()
            .filter(|n| !n.is_empty())
            .map(PathBuf::from);
        Ok(Engine {
            claude: var("THREADLINE_CLAUDE")
                .or_else(|| var("CLAUDE_CONFIG_DIR"))
                .unwrap_or_else(|| home.join(".claude")),
            store: var("THREADLINE_STORE")
                .or(chosen)
                .unwrap_or_else(|| own.join("memory")),
            home,
            program,
            chats: RefCell::default(),
        })
    }

    pub fn state(&self) -> PathBuf {
        self.store.join(".state")
    }

    fn file(&self, slug: &str) -> Res<PathBuf> {
        if valid_slug(slug) {
            Ok(self.store.join(format!("{slug}.md")))
        } else {
            Err("Bad name".into())
        }
    }

    fn archived(&self, slug: &str) -> Res<PathBuf> {
        self.file(slug)?;
        Ok(self.store.join("archive").join(format!("{slug}.md")))
    }

    /// Keeps the file in step with the record: archived and blocked notes leave the searchable folder.
    fn place(&self, slug: &str, r: &Value) -> Res<()> {
        let (mut to, mut other) = (self.file(slug)?, self.archived(slug)?);
        if !live(r) {
            std::mem::swap(&mut to, &mut other);
        }
        let text = match read(&to).or_else(|| read(&other)) {
            Some(old) => revise(&old, slug, r),
            None => render(slug, r),
        };
        if read(&to).as_ref() != Some(&text) {
            write_atomic(&to, &text, false).map_err(|e| e.to_string())?;
        }
        gone(&other)
    }

    // ---------- state ----------

    pub fn load(&self) -> Res<Value> {
        let files = ["state.json", "state.spare.json"].map(|f| read(&self.state().join(f)));
        if files.iter().all(Option::is_none) {
            return Ok(json!({ "version": 1, "lessons": {}, "repeats": [] }));
        }
        files
            .into_iter()
            .flatten()
            .filter_map(|raw| serde_json::from_str::<Value>(&raw).ok())
            .find(|st| st["lessons"].is_object())
            // Never silently start again with nothing.
            .ok_or_else(|| "The record of your notes is damaged, so nothing was changed".into())
    }

    fn lock(&self) -> Res<Lock> {
        let lock = self.state().join("lock");
        // Longer than a slow computer needs, and shorter than the age at which a lock counts as abandoned.
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            match fs::create_dir(&lock) {
                Ok(()) => return Ok(Lock(lock)),
                Err(e)
                    if !matches!(
                        e.kind(),
                        io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied
                    ) =>
                {
                    return Err(e.to_string());
                }
                Err(_) => {}
            }
            let old = fs::metadata(&lock)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok());
            if old.is_some_and(|age| age > Duration::from_secs(20)) && fs::remove_dir(&lock).is_ok()
            {
                continue;
            }
            if Instant::now() > end {
                return Err("Memory is busy, try again".into());
            }
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn locked<T>(&self, change: impl FnOnce(&mut Value) -> Res<T>) -> Res<T> {
        for d in [self.state(), self.store.join("archive")] {
            private_folder(&d).map_err(|e| e.to_string())?;
        }
        let _lock = self.lock()?;
        let mut st = self.load()?;
        let out = change(&mut st)?;
        for r in st["lessons"]
            .as_object_mut()
            .into_iter()
            .flat_map(Map::values_mut)
        {
            scrub(r);
        }
        for m in st
            .get_mut("moments")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            m["quote"] = redact(s(m, "quote")).into();
        }
        self.write_index(&mut st)?;
        let text = serde_json::to_string(&st).map_err(|e| e.to_string())?;
        for f in ["state.json", "state.spare.json"] {
            write_atomic(&self.state().join(f), &text, true).map_err(|e| e.to_string())?;
        }
        Ok(out)
    }

    // ---------- evidence: what the person really typed ----------

    fn transcript(&self, session: &str) -> Option<PathBuf> {
        let ok = (8..=64).contains(&session.len())
            && session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !ok {
            return None;
        }
        let all = fs::read_dir(self.claude.join("projects")).ok()?;
        all.flatten()
            .map(|d| d.path().join(format!("{session}.jsonl")))
            .find(|f| f.exists())
    }

    pub fn chat(&self, session: &str) -> Arc<Chat> {
        let file = self.transcript(session);
        let stamp = file
            .as_ref()
            .and_then(|f| fs::metadata(f).ok())
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if let Some(old) = self.chats.borrow().get(session)
            && stamp.is_some()
            && old.stamp == stamp
        {
            return Arc::clone(old);
        }
        let chat = Arc::new(Chat {
            stamp,
            ..read_chat(file.as_deref())
        });
        self.chats
            .borrow_mut()
            .insert(session.to_owned(), Arc::clone(&chat));
        chat
    }

    pub fn verify_quote(&self, session: &str, quote: &str, about: Option<&str>) -> bool {
        let q = norm(&redact(quote));
        let q = q.trim_matches(['.', '…', ' ']);
        if len(q) < 10
            || q.split(' ').count() < 3
            || !self
                .chat(session)
                .prompts
                .iter()
                .any(|p| norm(p).contains(q))
        {
            return false;
        }
        // The quote has to be about the note.
        about.is_none_or(|a| !wordset(a).is_disjoint(&wordset(quote)))
    }

    fn project_of(&self, session: &str) -> String {
        let cwd = &self.chat(session).cwd;
        if temporary(cwd) {
            String::new()
        } else {
            cwd.clone()
        }
    }

    // ---------- admitting and re-checking notes ----------

    fn activate(&self, st: &mut Value, slug: &str, by: &str, note: &str, now: i64) -> Res<()> {
        let r = &mut st["lessons"][slug];
        set_status(r, "active", "");
        r["reviewed"] = now.into();
        r["refutes"] = 0.into();
        if by == "you" {
            r["approved"] = true.into();
            drop_key(r, "prev");
        }
        r["deps"] = names(r, "dependsOn")
            .into_iter()
            .map(|f| {
                let h = dep_hash(&f);
                (f, h.into())
            })
            .collect::<Map<_, _>>()
            .into();
        log(r, by, "confirmed", note, now);
        let title = s(r, "title").to_owned();
        for old in names(r, "supersedes") {
            let Some(o) = st["lessons"].get_mut(&old) else {
                continue;
            };
            if old == slug || !live(o) || (permanent(o) && by != "you") {
                continue;
            }
            set_status(o, "archived", &format!("Replaced by “{title}”"));
            o["pinned"] = false.into();
            log(o, by, "replaced", &title, now);
            self.place(&old, o)?;
        }
        Ok(())
    }

    fn admit(&self, st: &mut Value, slug: &str, doc: &Doc, now: i64, created: i64) -> Res<()> {
        let mut r = json!({});
        pick(&mut r, doc);
        let all = format!("{} {}", s(&r, "title"), doc.body);
        let project = if doc.kind == "project" || doc.scope == "project" {
            self.project_of(&doc.session)
        } else {
            String::new()
        };
        let said = !doc.quote.is_empty() && self.verify_quote(&doc.session, &doc.quote, Some(&all));
        let mut scope = match doc.scope.as_str() {
            "" if doc.kind == "project" => "project",
            "" if said || doc.kind == "preference" => "global",
            given => given,
        };
        if scope == "project" && project.is_empty() {
            scope = "";
        }
        r["created"] = created.into();
        r["pinned"] = false.into();
        r["refutes"] = 0.into();
        r["confirms"] = json!([]);
        r["history"] = json!([]);
        r["project"] = project.as_str().into();
        r["source"] = if said { "you" } else { "claude" }.into();
        r["scope"] = scope.into();
        let why = if said {
            "From your own words"
        } else if !doc.evidence.is_empty() {
            &doc.evidence
        } else if !doc.quote.is_empty() {
            "The quote was not found in your messages"
        } else {
            "Claude's own conclusion"
        };
        log(
            &mut r,
            if said { "you" } else { "claude" },
            "learned",
            why,
            created,
        );

        let archive =
            |st: &mut Value, why: &str| set_status(&mut st["lessons"][slug], "archived", why);
        st["lessons"][slug] = r.clone();
        if all.contains(MARK) && terms(&all.replace(MARK, ""), 24).is_empty() {
            archive(st, "It only held a password or key");
            return Ok(());
        }
        let (mut twin, mut best) = (String::new(), 0.0);
        for (k, o) in notes(st) {
            if k == slug
                || s(o, "project") != project
                || (s(o, "status") == "archived" && !yes(o, "rejected"))
            {
                continue;
            }
            let alike = similarity(&all, &format!("{} {}", s(o, "title"), s(o, "body")));
            if alike > best {
                (twin, best) = (k.clone(), alike);
            }
        }
        if best >= 0.65 && !doc.supersedes.contains(&twin) {
            let o = st["lessons"][&twin].clone();
            if !yes(&o, "rejected") {
                archive(st, &format!("Same as “{}”", s(&o, "title")));
                let other = s(&o, "session");
                if said && s(&o, "status") != "suspended" {
                    if s(&o, "scope").is_empty() {
                        st["lessons"][&twin]["scope"] = scope.into();
                    }
                    self.heard(st, &twin, &doc.session, &doc.quote, now)?;
                } else if s(&o, "status") == "candidate"
                    && s(&o, "kind") != "preference"
                    && !s(&o, "scope").is_empty()
                    && !doc.session.is_empty()
                    && !other.is_empty()
                    && doc.session != other
                    && self.chat(&doc.session).found
                    && !self.shown(&doc.session).contains(&twin)
                {
                    push(
                        &mut st["lessons"][&twin],
                        "confirms",
                        json!({ "session": doc.session, "at": now }),
                    );
                    self.activate(
                        st,
                        &twin,
                        "claude",
                        "Learned again independently in another session",
                        now,
                    )?;
                }
                return Ok(());
            }
            if !said {
                archive(st, "You rejected this before");
                return Ok(());
            }
        }
        if said && !scope.is_empty() && enough(&r) {
            return self.activate(st, slug, "you", &format!("“{}”", doc.quote), now);
        }
        let same = notes(st)
            .filter(|(k, o)| {
                *k != slug
                    && !doc.session.is_empty()
                    && s(o, "session") == doc.session
                    && s(o, "source") == "claude"
                    && s(o, "status") != "archived"
            })
            .count();
        if !said && same >= MAX_PER_SESSION {
            archive(
                st,
                &format!("More than {MAX_PER_SESSION} unproven notes from one session"),
            );
            return Ok(());
        }
        let unclear = if scope.is_empty() {
            "Unclear whether this applies everywhere or to one project"
        } else {
            ""
        };
        set_status(&mut st["lessons"][slug], "candidate", unclear);
        Ok(())
    }

    fn heard(&self, st: &mut Value, slug: &str, session: &str, quote: &str, now: i64) -> Res<()> {
        let r = &mut st["lessons"][slug];
        let known = list(r, "support")
            .iter()
            .any(|x| s(x, "session") == session);
        if (session != s(r, "session") || s(r, "source") != "you") && !known {
            push(
                r,
                "support",
                json!({ "session": session, "quote": cut(&flat(quote), 300), "at": now }),
            );
        }
        if s(r, "status") != "active" && enough(r) {
            if s(r, "source") != "you" {
                r["source"] = "you".into();
                r["quote"] = quote.into();
                r["session"] = session.into();
            }
            self.activate(st, slug, "you", "You said it again", now)?;
        }
        Ok(())
    }

    fn edited(&self, st: &mut Value, slug: &str, doc: &Doc, now: i64) -> Res<()> {
        let r = st["lessons"][slug].clone();
        let said = !doc.quote.is_empty()
            && flat(&doc.quote) != flat(s(&r, "quote"))
            && self.verify_quote(
                &doc.session,
                &doc.quote,
                Some(&format!("{} {}", doc.title, doc.body)),
            );
        let firm = said && (doc.kind != "preference" || lasting(&doc.quote));
        if permanent(&r) && !firm {
            // Only you can change a preference. Claude's version becomes a suggestion instead.
            let waiting = notes(st)
                .find(|(_, x)| s(x, "status") == "candidate" && s(x, "suggests") == slug)
                .map(|(k, _)| k.clone());
            let name = waiting.unwrap_or_else(|| free(st, &format!("{slug}-suggestion"), 2));
            let mut n = json!({});
            pick(&mut n, doc);
            for (k, v) in [
                ("created", now.into()),
                ("pinned", false.into()),
                ("refutes", 0.into()),
                ("confirms", json!([])),
                ("history", json!([])),
                ("source", "claude".into()),
                ("project", r["project"].clone()),
                ("scope", r["scope"].clone()),
                ("supersedes", json!([slug])),
                ("suggests", slug.into()),
            ] {
                n[k] = v;
            }
            set_status(
                &mut n,
                "candidate",
                &format!("Claude suggests changing “{}”", s(&r, "title")),
            );
            log(
                &mut n,
                "claude",
                "learned",
                "Suggested change to one of your preferences",
                now,
            );
            scrub(&mut n);
            self.place(&name, &n)?;
            st["lessons"][name] = n;
            return Ok(());
        }
        let n = &mut st["lessons"][slug];
        pick(n, doc);
        if doc.scope.is_empty() {
            n["scope"] = r["scope"].clone();
        }
        n["approved"] = false.into();
        n["support"] = json!([]);
        if s(n, "scope") == "project" && s(n, "project").is_empty() {
            let project = self.project_of(&doc.session);
            if project.is_empty() {
                n["scope"] = "".into();
            }
            n["project"] = project.into();
        }
        log(n, if said { "you" } else { "claude" }, "edited", "", now);
        if firm && !s(n, "scope").is_empty() {
            n["source"] = "you".into();
            return self.activate(st, slug, "you", &format!("“{}”", doc.quote), now);
        }
        n["source"] = "claude".into();
        set_status(
            n,
            "candidate",
            "The text changed, so it needs checking again",
        );
        Ok(())
    }

    /// Learns new and changed notes, and re-checks the old ones. `ended` is a chat that has just closed.
    pub fn sync(&self, ended: &str, now: i64) -> Res<()> {
        self.locked(|st| {
            let mut seen = HashSet::new();
            let mut files: Vec<(String, SystemTime)> = fs::read_dir(&self.store)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().into_string().ok()?;
                    let slug = name.strip_suffix(".md").filter(|_| name != "MEMORY.md")?;
                    Some((slug.to_owned(), e.metadata().ok()?.modified().ok()?))
                })
                .collect();
            files.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            for (slug, mtime) in files.into_iter().filter(|f| valid_slug(&f.0)) {
                let path = self.store.join(format!("{slug}.md"));
                let Some(raw) = read(&path) else { continue };
                let text = redact(&raw);
                if text != raw {
                    write_atomic(&path, &text, false).map_err(|e| e.to_string())?;
                }
                let doc = parse(&text);
                if doc.title.is_empty() && doc.body.is_empty() {
                    continue;
                }
                seen.insert(slug.clone());
                let created = millis(mtime).min(now);
                let r = &st["lessons"][&slug];
                if r.is_null() {
                    self.admit(st, &slug, &doc, now, created)?;
                } else if !live(r) {
                    // A new file reusing the name of an archived note.
                    let name = free(st, &format!("{slug}-2"), 3);
                    // The copy keeps whatever else the new file's header holds.
                    write_atomic(&self.file(&name)?, &text, false).map_err(|e| e.to_string())?;
                    self.admit(st, &name, &doc, now, created)?;
                    self.place(&name, &st["lessons"][&name])?;
                } else if doc_print(&doc) != s(r, "hash") {
                    let or = |a: &str, b: &str| {
                        if a.is_empty() {
                            b.to_owned()
                        } else {
                            a.to_owned()
                        }
                    };
                    let same = Doc {
                        scope: s(r, "scope").into(),
                        title: cut(&doc.title, 240),
                        plain: or(&doc.plain, s(r, "plain")),
                        mistake: or(&doc.mistake, s(r, "mistake")),
                        ..doc.clone()
                    };
                    if doc_print(&same) != fingerprint(r) {
                        self.edited(st, &slug, &doc, now)?;
                    }
                }
            }
            for slug in slugs(st) {
                let r = &mut st["lessons"][&slug];
                if live(r) && !seen.contains(&slug) && !self.file(&slug)?.exists() {
                    const TRIED: &str = "Claude tried to remove this";
                    if !permanent(r) {
                        set_status(r, "archived", "Claude removed it");
                        log(r, "claude", "archived", "Claude removed it", now);
                    } else if s(r, "reason") != TRIED {
                        r["reason"] = TRIED.into();
                        log(
                            r,
                            "claude",
                            "removal refused",
                            "Only you can remove a preference",
                            now,
                        );
                    }
                }
                age(r, now);
                scrub(r);
                self.place(&slug, r)?;
            }
            st["repeats"] = self.repeats(st);
            st["moments"] = self.moments(st, ended, now)?;
            st["synced"] = now.into();
            self.sweep(now);
            Ok(())
        })
    }

    // ---------- decisions ----------

    /// The inner result is what to tell the asker. It is an error only after the change itself was kept.
    fn act<T>(&self, slug: &str, change: impl FnOnce(&mut Value) -> Res<T>) -> Res<T> {
        self.locked(|st| {
            one(st, slug)?;
            let out = change(st)?;
            self.place(slug, &st["lessons"][slug])?;
            Ok(out)
        })
    }

    pub fn confirm(&self, slug: &str, say: &Say) -> Res<String> {
        let now = say.now();
        self.act(slug, |st| {
            let r = one(st, slug)?.clone();
            let replaces_yours = names(&r, "supersedes").iter().any(|x| permanent(&st["lessons"][x]));
            let status = s(&r, "status");
            if !say.you && s(&r, "kind") == "preference" && ["candidate", "stale"].contains(&status) {
                if say.quote.is_empty() || !self.verify_quote(&say.session, &say.quote, None) {
                    return Err("A preference needs the user's own words: pass --quote with what they said in this chat, or let them approve it on the page".into());
                }
                if replaces_yours && !lasting(&say.quote) {
                    return Err("This would replace one of your preferences, so only you can confirm it".into());
                }
                if s(&r, "scope").is_empty() {
                    st["lessons"][slug]["scope"] = "global".into();
                }
                self.heard(st, slug, &say.session, &say.quote, now)?;
                return Ok(if s(&st["lessons"][slug], "status") == "active" {
                    Ok("active".to_owned())
                } else {
                    Err("Noted, but the user has only asked for this once, so it is not a lasting preference yet".to_owned())
                });
            }
            if say.you {
                let r = &mut st["lessons"][slug];
                if s(r, "scope").is_empty() {
                    r["scope"] = if s(r, "project").is_empty() { "global" } else { "project" }.into();
                }
                r["rejected"] = false.into();
            } else {
                let problem = if !["candidate", "stale", "active"].contains(&status) {
                    "Only you can bring this back"
                } else if len(&flat(&say.evidence)) < 15 {
                    "Say what you observed: --evidence \"...\""
                } else if !self.chat(&say.session).found {
                    "Unknown session"
                } else if say.session == s(&r, "session") {
                    "A lesson must be confirmed in a different session from the one that wrote it"
                } else if s(&r, "scope").is_empty() {
                    "Scope is unclear, so only you can confirm this"
                } else if replaces_yours {
                    "This would replace one of your preferences, so only you can confirm it"
                } else {
                    ""
                };
                if !problem.is_empty() {
                    return Err(problem.into());
                }
                push(&mut st["lessons"][slug], "confirms", json!({ "session": say.session, "at": now, "evidence": cut(&flat(&say.evidence), 300) }));
            }
            let hash = fingerprint(&st["lessons"][slug]);
            st["lessons"][slug]["hash"] = hash.into();
            let note = if say.evidence.is_empty() { "Approved by you" } else { &say.evidence };
            self.activate(st, slug, say.by(), note, now)?;
            Ok(Ok("active".to_owned()))
        })?
    }

    /// "Forget that" counts only if it is about this note, or this note had just come up.
    fn meant(&self, r: &Value, slug: &str, say: &Say) -> bool {
        const ENDING: [&str; 6] = ["forget", "remove", "delete", "wrong", "not true", "stop"];
        if say.quote.is_empty() {
            return false;
        }
        let about = [slug, s(r, "title"), s(r, "body"), s(r, "plain")].join(" ");
        let spaced: String = say
            .quote
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        self.verify_quote(&say.session, &say.quote, Some(&about))
            || (self.shown(&say.session).iter().any(|x| x == slug)
                && ENDING
                    .iter()
                    .any(|w| format!(" {spaced} ").contains(&format!(" {w} ")))
                && self.verify_quote(&say.session, &say.quote, None))
    }

    pub fn refute(&self, slug: &str, say: &Say) -> Res<String> {
        let now = say.now();
        self.act(slug, |st| {
            let r = &mut st["lessons"][slug];
            if say.you || self.meant(r, slug, say) {
                let note = if say.quote.is_empty() {
                    say.evidence.clone()
                } else {
                    format!("“{}”", say.quote)
                };
                reject(r, "You said this is wrong", "rejected", &note, now);
                return Ok(s(r, "status").to_owned());
            }
            let seen = flat(&say.evidence);
            if len(&seen) < 15 {
                return Err("Say what contradicts it: --evidence \"...\"".into());
            }
            if live(r) {
                log(r, "claude", "disputed", &say.evidence, now);
                if permanent(r) {
                    r["reason"] = "Claude found something that contradicts this".into();
                } else {
                    let times = num(r, "refutes") + 1;
                    r["refutes"] = times.into();
                    if times > 1 {
                        set_status(r, "archived", "Contradicted twice");
                    } else {
                        set_status(
                            r,
                            "suspended",
                            &format!("Contradicted: {}", cut(&seen, 160)),
                        );
                    }
                }
            }
            Ok(s(r, "status").to_owned())
        })
    }

    pub fn retire(&self, slug: &str, say: &Say) -> Res<String> {
        let now = say.now();
        self.act(slug, |st| {
            let r = &mut st["lessons"][slug];
            if !say.you && !self.meant(r, slug, say) {
                return Err("Only the user can remove a memory: pass --quote with their exact words, or use refute".into());
            }
            reject(r, "You removed it", "removed", &say.quote, now);
            Ok(s(r, "status").to_owned())
        })
    }

    // The functions below are for you: the page and a terminal use them.

    pub fn undo(&self, slug: &str) -> Res<String> {
        self.act(slug, |st| {
            let r = &mut st["lessons"][slug];
            let Value::Object(prev) = r["prev"].take() else {
                return Err("Nothing to undo".into());
            };
            for (k, v) in prev {
                r[k] = v;
            }
            drop_key(r, "prev");
            log(r, "you", "undone", "", now());
            Ok(s(r, "status").to_owned())
        })
    }

    pub fn restore(&self, slug: &str) -> Res<String> {
        self.confirm(
            slug,
            &Say {
                evidence: "Restored by you".into(),
                ..Say::you()
            },
        )
    }

    /// Looks again at a preference nobody approved by hand. `quotes` are other times you said it.
    pub fn recheck(&self, slug: &str, quotes: &[(String, String)]) -> Res<String> {
        self.act(slug, |st| {
            let r = &mut st["lessons"][slug];
            let by_hand = list(r, "history").iter().any(|h| {
                s(h, "by") == "you"
                    && s(h, "action") == "confirmed"
                    && !s(h, "note").starts_with('“')
            });
            if s(r, "kind") != "preference" || yes(r, "manual") || by_hand {
                return Ok("you approved this".into());
            }
            r["support"] = quotes
                .iter()
                .filter(|(session, quote)| {
                    session != s(r, "session") && self.verify_quote(session, quote, None)
                })
                .map(|(session, quote)| json!({ "session": session, "quote": quote, "at": now() }))
                .collect();
            r["approved"] = false.into();
            if enough(r) {
                r["approved"] = true.into();
            } else {
                set_status(r, "candidate", "");
                log(
                    r,
                    "system",
                    "asked",
                    "You asked for this once, so it needs your say",
                    now(),
                );
            }
            Ok(s(r, "status").to_owned())
        })
    }

    pub fn pin(&self, slug: &str, on: bool) -> Res<bool> {
        self.act(slug, |st| {
            let r = &mut st["lessons"][slug];
            if on && s(r, "status") != "active" {
                return Err("Only confirmed memories can be pinned".into());
            }
            r["pinned"] = on.into();
            log(r, "you", if on { "pinned" } else { "unpinned" }, "", now());
            Ok(on)
        })
    }

    /// Erases a note for good. Other notes may name it ("Replaced by ..."), so those mentions go too.
    pub fn purge(&self, slug: &str) -> Res<()> {
        self.locked(|st| {
            let title = s(one(st, slug)?, "title").to_owned();
            gone(&self.file(slug)?)?;
            gone(&self.archived(slug)?)?;
            drop_key(&mut st["lessons"], slug);
            for r in st["lessons"]
                .as_object_mut()
                .into_iter()
                .flat_map(Map::values_mut)
            {
                if !title.is_empty() {
                    r["reason"] = s(r, "reason").replace(&title, "an erased note").into();
                    for h in r["history"].as_array_mut().into_iter().flatten() {
                        h["note"] = s(h, "note").replace(&title, "an erased note").into();
                    }
                }
                if s(r, "suggests") == slug {
                    drop_key(r, "suggests");
                }
                r["supersedes"] = names(r, "supersedes")
                    .into_iter()
                    .filter(|x| x != slug)
                    .collect();
            }
            Ok(())
        })
    }

    /// Adds or changes a note by hand. `n` holds what the page sends.
    pub fn save(&self, n: &Value) -> Res<String> {
        let title = flat(s(n, "title"));
        let body = text::trim(s(n, "body")).to_owned();
        if len(&title) < 4 {
            return Err("Write a few words so I know what to remember".into());
        }
        if len(&title) > 240 || len(&body) > 8000 {
            return Err("That's a bit long for one note. Try one idea at a time".into());
        }
        let or = |k: &str, other: &str| n[k].as_str().unwrap_or(other).to_owned();
        let kind = or("kind", "preference");
        if !["preference", "lesson", "project"].contains(&kind.as_str()) {
            return Err("Unknown type".into());
        }
        let (title, body, why, plain) = (
            redact(&title),
            redact(&body),
            redact(s(n, "why")),
            redact(s(n, "plain")),
        );
        if !text::has_word(&title.replace(MARK, "")) {
            return Err("That looks like only a password or key, so I didn't keep it".into());
        }
        let project = s(n, "project");
        let in_project = kind == "project" || or("scope", "global") == "project";
        if in_project && project.is_empty() {
            return Err("Choose which project folder this belongs to".into());
        }
        let at = now();
        self.locked(|st| {
            let given = s(n, "slug");
            let slug = if given.is_empty() {
                let base = text::slugify(&title);
                let slug = if valid_slug(&base) { free(st, &base, 2) } else { free(st, &format!("{base}-2"), 3) };
                st["lessons"][&slug] = json!({ "created": at, "source": "you", "manual": true, "session": "", "quote": "", "evidence": "", "dependsOn": [], "supersedes": [], "confirms": [], "history": [], "pinned": false });
                slug
            } else {
                given.to_owned()
            };
            one(st, &slug)?;
            let r = &mut st["lessons"][&slug];
            r["title"] = title.into();
            r["plain"] = flat(&plain).into();
            if let Some(m) = n["mistake"].as_str() {
                r["mistake"] = flat(m).into();
            }
            r["body"] = body.into();
            r["kind"] = kind.into();
            r["scope"] = if in_project { "project" } else { "global" }.into();
            r["project"] = if in_project { project } else { "" }.into();
            r["rejected"] = false.into();
            if !why.is_empty() || given.is_empty() {
                r["note"] = flat(&why).into();
            }
            r["hash"] = fingerprint(r).into();
            let (did, note) = if given.is_empty() { ("added", "Added by you") } else { ("edited", "Edited by you") };
            log(r, "you", did, &why, at);
            self.activate(st, &slug, "you", note, at)?;
            self.place(&slug, &st["lessons"][&slug])?;
            Ok(slug)
        })
    }

    /// Adds an everyday wording for the page. The note Claude follows does not change, and an existing wording is never replaced.
    pub fn explain(&self, slug: &str, plain: &str, mistake: &str, when: &[String]) -> Res<String> {
        self.act(slug, |st| {
            let r = &mut st["lessons"][slug];
            if list(r, "when").is_empty() && !when.is_empty() {
                r["when"] = json!(when);
            }
            for (key, text, max) in [("plain", plain, 240), ("mistake", mistake, 300)] {
                if s(r, key).is_empty() && !text.is_empty() {
                    r[key] = cut(&flat(text), max).into();
                }
            }
            r["hash"] = fingerprint(r).into();
            Ok(s(r, "plain").to_owned())
        })
    }

    pub fn dismiss(&self, key: &str) -> Res<()> {
        self.locked(|st| {
            push(st, "dismissed", text::first(key, 40).into());
            for many in ["repeats", "moments"] {
                st[many] = list(st, many)
                    .iter()
                    .filter(|x| s(x, "key") != key)
                    .cloned()
                    .collect();
            }
            Ok(())
        })
    }

    // ---------- what Claude sees at the start of every session ----------

    fn write_index(&self, st: &mut Value) -> Res<()> {
        let me = &self.program;
        let mut out = format!(
            "# Memory
Script-kept: do not edit. Relevant memories are recalled automatically; for more: `\"{me}\" search \"...\"`.
Save corrections, your own mistakes, hard-won fixes and lasting preferences. A one-off request is not a preference. Never save credentials.
In each file's `metadata` add `kind` preference|lesson|project, `scope` global|project, `plain` (one everyday sentence to the user: \"You like...\"), `when` [2-3 short situations it matters in], `quote` (their exact words) or `evidence`; after a mistake, `mistake` (what went wrong, everyday words). Optional: `depends_on` [paths], `supersedes` [names].
If one proves right or wrong, or the user says forget it: `\"{me}\" confirm|refute|retire <name> --evidence \"...\" --quote \"...\"`
"
        );
        let mut rows: Vec<_> = notes(st)
            .filter(|(_, r)| {
                s(r, "status") == "active"
                    && s(r, "scope") == "global"
                    && (yes(r, "pinned") || s(r, "kind") == "preference")
            })
            .collect();
        rows.sort_by_key(|(_, r)| {
            (
                !yes(r, "pinned"),
                s(r, "source") != "you",
                -num(r, "reviewed"),
            )
        });
        let mut kept = HashSet::new();
        for (slug, r) in rows {
            let head = if kept.is_empty() {
                "\nConfirmed:\n"
            } else {
                ""
            };
            let line = format!(
                "{head}- [{slug}]({slug}.md): {}\n",
                cut(&flat(s(r, "title")), 140)
            );
            if out.len() + line.len() <= INDEX_BYTES {
                out += &line;
                kept.insert(slug.clone());
            }
        }
        let at = now();
        for (slug, r) in st["lessons"].as_object_mut().into_iter().flatten() {
            if !kept.contains(slug) {
                drop_key(r, "indexed");
            } else if num(r, "indexed") == 0 {
                r["indexed"] = at.into();
            }
        }
        let f = self.store.join("MEMORY.md");
        if read(&f).as_ref() == Some(&out) {
            Ok(())
        } else {
            write_atomic(&f, &out, false).map_err(|e| e.to_string())
        }
    }

    // ---------- recall ----------

    pub fn recall(&self, text: &str, ask: &Ask) -> Res<Vec<(String, Value)>> {
        let words = terms(text, 24);
        if words.len() < if ask.near.is_some() { 2 } else { 1 } {
            return Ok(Vec::new());
        }
        let st = self.load()?;
        let wanted = |r: &Value| {
            let status = s(r, "status");
            let place = s(r, "scope") == "global"
                || (s(r, "scope") == "project" && inside(ask.cwd, s(r, "project")));
            let shown = num(r, "indexed") != 0 && num(r, "indexed") < ask.since; // Claude already has it from the start of the chat
            !yes(r, "rejected")
                && (status == "active"
                    || (ask.unverified && ["candidate", "stale"].contains(&status)))
                && place
                && !shown
        };
        struct Note<'a> {
            slug: &'a String,
            r: &'a Value,
            title: HashSet<String>,
            body: HashSet<String>,
            score: f64,
            in_title: usize,
            n: usize,
        }
        let mut all: Vec<Note> = notes(&st)
            .filter(|(_, r)| live(r))
            .map(|(slug, r)| Note {
                slug,
                r,
                title: text::index(&format!("{} {slug}", s(r, "title"))),
                body: text::index(s(r, "body")),
                score: 0.0,
                in_title: 0,
                n: 0,
            })
            .collect();
        let total = all.len() as f64;
        for w in &words {
            let hits: Vec<(usize, bool)> = all
                .iter()
                .enumerate()
                .filter_map(|(i, x)| {
                    let title = text::found(&x.title, w);
                    (title || text::found(&x.body, w)).then_some((i, title))
                })
                .collect();
            // A word that few notes have says more than one they all have.
            let rare = (1.0 + (total + 1.0) / (hits.len() as f64 + 0.5)).ln();
            for (i, title) in hits {
                all[i].score += rare * if title { 2.0 } else { 0.7 };
                all[i].in_title += usize::from(title);
                all[i].n += 1;
            }
        }
        let mut out = Vec::new();
        for x in all {
            if !wanted(x.r) || ask.skip.contains(x.slug) {
                continue;
            }
            let near = ask.near.as_ref().and_then(|m| m.get(x.slug)).copied();
            let least = if ask.unverified && (x.n as f64) < words.len() as f64 * 0.4 {
                3
            } else {
                2
            };
            let by_words = x.n >= least
                && x.in_title >= if ask.unverified { 2 } else { 1 }
                && x.score / (2.0 + total).ln() >= 1.2;
            // Shared words with a clearly different meaning are a coincidence; a close meaning needs no shared words.
            let good = if by_words {
                near.is_none_or(|n| n >= FAR)
            } else {
                near.is_some_and(|n| n >= CLOSE)
            };
            if good {
                let near = near.unwrap_or(0.0);
                let rank = near + if by_words { 0.1 } else { 0.0 };
                out.push(Hit {
                    slug: x.slug.clone(),
                    r: x.r.clone(),
                    score: x.score,
                    title: x.in_title,
                    n: x.n,
                    by_words,
                    near,
                    rank,
                });
            }
        }
        // A second note has to be nearly as close as the best one, or it is probably only in the same area.
        let best = out.iter().map(|e| e.near).fold(f64::NEG_INFINITY, f64::max);
        out.retain(|e| e.by_words || e.near >= best - TOGETHER);
        out.sort_by(|a, b| {
            let active = |e: &Hit| s(&e.r, "status") == "active";
            active(b)
                .cmp(&active(a))
                .then(b.rank.total_cmp(&a.rank))
                .then(b.score.total_cmp(&a.score))
        });
        debug_assert!(out.iter().all(|e| e.title <= e.n));
        Ok(out
            .into_iter()
            .take(ask.limit)
            .map(|e| (e.slug, e.r))
            .collect())
    }

    // ---------- per-session notes: what was already shown ----------

    fn sess_file(&self, id: &str) -> PathBuf {
        let id: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
            .collect();
        self.state().join("sessions").join(format!("{id}.json"))
    }

    fn sess(&self, id: &str) -> Value {
        read(&self.sess_file(id))
            .and_then(|t| serde_json::from_str(&t).ok())
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}))
    }

    fn shown(&self, id: &str) -> Vec<String> {
        names(&self.sess(id), "shown")
    }

    fn save_sess(&self, id: &str, v: &Value) -> Res<()> {
        private_folder(&self.state().join("sessions")).map_err(|e| e.to_string())?;
        write_atomic(&self.sess_file(id), &v.to_string(), false).map_err(|e| e.to_string())
    }

    fn sessions(&self) -> Vec<String> {
        let mut all: Vec<String> = fs::read_dir(self.state().join("sessions"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".json")?.to_owned()))
            .collect();
        all.sort();
        all
    }

    fn sweep(&self, now: i64) {
        for f in fs::read_dir(self.state().join("sessions"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if f.metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| now - millis(t) > 30 * DAY)
            {
                let _ = fs::remove_file(f.path());
            }
        }
    }

    /// Corrections nobody wrote down. They wait on the page for you instead of being lost.
    fn moments(&self, st: &Value, ended: &str, now: i64) -> Res<Value> {
        let hidden = names(st, "dismissed");
        let mut out: Vec<Value> = list(st, "moments")
            .iter()
            .filter(|m| !hidden.iter().any(|h| h == s(m, "key")) && now - num(m, "at") < 14 * DAY)
            .cloned()
            .collect();
        for id in self.sessions() {
            let mut sess = self.sess(&id);
            let last = [num(&sess, "last"), num(&sess, "start"), now]
                .into_iter()
                .find(|t| *t != 0)
                .unwrap_or(now);
            if id != ended && now - last < DAY / 4 {
                continue;
            }
            let mut found: Vec<(String, i64)> = list(&sess, "moments")
                .iter()
                .map(|m| (s(m, "quote").to_owned(), num(m, "at")))
                .collect();
            if id == ended {
                found.extend(
                    self.chat(&id)
                        .refusals
                        .iter()
                        .filter(|x| correcting(&x.0))
                        .cloned(),
                );
            }
            for (quote, at) in found {
                let key = sha(format!("{id}{quote}"));
                let learned = notes(st)
                    .any(|(_, l)| s(l, "session") == id && num(l, "created") > at - 60_000);
                if !learned && !hidden.contains(&key) && !out.iter().any(|x| s(x, "key") == key) {
                    out.push(json!({ "key": key, "session": id, "quote": cut(&flat(&redact(&quote)), 240), "at": at }));
                }
            }
            if !list(&sess, "moments").is_empty() {
                sess["moments"] = json!([]);
                self.save_sess(&id, &sess)?;
            }
        }
        out.sort_by_key(|m| -num(m, "at"));
        out.truncate(5);
        Ok(out.into())
    }

    /// The same problem in two or more chats. Session notes are kept for 30 days.
    fn repeats(&self, st: &Value) -> Value {
        let hidden = names(st, "dismissed");
        let mut groups: Vec<Value> = Vec::new();
        for id in self.sessions() {
            for e in list(&self.sess(&id), "errors") {
                if let Some(g) = groups.iter_mut().find(|g| g["key"] == e["key"]) {
                    g["sessions"] = (num(g, "sessions") + 1).into();
                    g["last"] = num(g, "last").max(num(e, "at")).into();
                } else {
                    groups.push(json!({ "key": e["key"], "text": e["text"], "sessions": 1, "last": num(e, "at") }));
                }
            }
        }
        groups.retain(|g| num(g, "sessions") > 1 && !hidden.iter().any(|h| h == s(g, "key")));
        groups.sort_by_key(|g| -num(g, "last"));
        groups.truncate(12);
        groups.into()
    }

    // ---------- hooks ----------

    /// Returns what Claude Code should be told, or nothing.
    pub fn hook(&self, input: &Value, brain: Option<&dyn Brain>) -> Res<String> {
        let (event, id, at) = (s(input, "hook_event_name"), s(input, "session_id"), now());
        let say = |t: String| {
            if t.is_empty() {
                t
            } else {
                json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": t } })
                    .to_string()
            }
        };
        match event {
            "SessionStart" if input["source"] == "compact" => {
                let (mut sess, st) = (self.sess(id), self.load()?);
                let items: Vec<(String, Value)> = names(&sess, "shown")
                    .into_iter()
                    .rev()
                    .map(|slug| {
                        let r = st["lessons"][&slug].clone();
                        (slug, r)
                    })
                    .filter(|(_, r)| s(r, "status") == "active")
                    .take(4)
                    .collect();
                let (text, used) = block(&items, PROMPT_CHARS, "Used earlier in this session:");
                if names(&sess, "shown") != used {
                    sess["shown"] = json!(used);
                    self.save_sess(id, &sess)?;
                }
                return Ok(say(text));
            }
            "SessionStart" => return self.sync("", at).map(|()| String::new()),
            "SessionEnd" => return self.sync(id, at).map(|()| String::new()),
            "UserPromptSubmit" | "PostToolUseFailure" => {}
            _ => return Ok(String::new()),
        }
        let error = event == "PostToolUseFailure";
        if error && truthy(&input["is_interrupt"]) {
            return Ok(String::new());
        }
        let text = if error {
            cut(&plain_text(&input["error"]), 700)
        } else {
            text::first(&text::own_words(s(input, "prompt")), 6000).to_owned()
        };
        if text::trim(&text).is_empty() {
            return Ok(String::new()); // messages from helpers and other programs are not from you
        }
        let mut sess = self.sess(id);
        if num(&sess, "start") == 0 {
            sess["start"] = at.into();
        }
        if !sess["shown"].is_array() {
            sess["shown"] = json!([]);
        }
        sess["last"] = at.into();
        // A failed tool is only written down when there is something new to remember about it.
        let mut changed = !error;
        if error {
            let before = sess["errors"].clone();
            note_error(&mut sess, &text, at);
            changed = sess["errors"] != before;
        } else {
            sess["n"] = (num(&sess, "n") + 1).into();
        }
        let ask = Ask {
            cwd: s(input, "cwd"),
            skip: &names(&sess, "shown"),
            since: num(&sess, "start"),
            unverified: error,
            limit: if error { 1 } else { 3 },
            near: brain.and_then(|b| b.similar(&text)),
        };
        let found = self.recall(&text, &ask).unwrap_or_default();
        let (max, intro) = if error {
            (ERROR_CHARS, "Seen before:")
        } else {
            (
                PROMPT_CHARS,
                "From past sessions. The current request wins if they differ:",
            )
        };
        let (mut out, used) = block(&found, max, intro);
        for slug in used {
            push(&mut sess, "shown", slug.into());
            changed = true;
        }
        if !error && len(&text) < 1500 {
            // The first message of a chat has nothing to correct yet.
            let plain = correcting(&text);
            let wrong = num(&sess, "n") > 1 && brain.map_or(plain, |b| b.correction(&text, plain));
            if wrong {
                push(
                    &mut sess,
                    "moments",
                    json!({ "quote": cut(&flat(&redact(&text)), 240), "at": at }),
                );
            }
            let tip = if wrong {
                NUDGE
            } else if len(&text) < 400 && lasting(&text) {
                WISH
            } else {
                ""
            };
            if !tip.is_empty() && at - num(&sess, "nudged") > 300_000 {
                sess["nudged"] = at.into();
                if !out.is_empty() {
                    out.push('\n');
                }
                out += tip;
            }
        }
        if changed {
            self.save_sess(id, &sess)?;
        }
        Ok(say(out))
    }

    // ---------- command line ----------

    /// Where QMD is installed, if you turned meaning search on.
    pub fn qmd(&self) -> Option<String> {
        read_config(&self.home)["qmd"]
            .as_str()
            .filter(|q| !q.is_empty())
            .map(str::to_owned)
    }

    /// A report, and whether everything is well. `awake` tells whether the meaning helper answers.
    pub fn doctor(&self, awake: bool) -> (String, bool) {
        let settings = || -> Res<Value> {
            let text =
                read(&self.claude.join("settings.json")).ok_or("Claude Code settings not found")?;
            serde_json::from_str(&text)
                .map_err(|_| "Claude Code settings are not plain JSON".into())
        };
        let hooks = || {
            let st = settings()?;
            let groups = st["hooks"]
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(|(_, g)| g.as_array().into_iter().flatten());
            let n = groups
                .flat_map(|g| list(g, "hooks"))
                .filter(|h| {
                    let c = s(h, "command").replace('\\', "/");
                    [
                        "/.threadline/bin/threadline.exe\" hook",
                        "/.threadline/bin/threadline\" hook",
                    ]
                    .iter()
                    .any(|end| c.ends_with(end))
                })
                .count();
            if n == 6 {
                Ok("installed".into())
            } else {
                Err(format!("{n} of 6 installed. Run setup again"))
            }
        };
        let folder = || {
            let st = settings()?;
            let given = s(&st, "autoMemoryDirectory");
            if same_folder(&self.home, given, &self.store) {
                Ok("Claude Code uses it".into())
            } else {
                Err("Claude Code is saving notes somewhere else. Run setup again".into())
            }
        };
        let meaning = self.qmd().is_some();
        let checks: [(&str, Res<String>); 6] = [
            (
                "notes",
                self.load()
                    .map(|st| format!("{} in {}", notes(&st).count(), self.store.display())),
            ),
            (
                "password remover",
                if has_secret("password: hunter2hunter2") {
                    Ok("working".into())
                } else {
                    Err("not working".into())
                },
            ),
            ("hooks", hooks()),
            ("notes folder", folder()),
            (
                "meaning search",
                Ok(if meaning { "on" } else { "off (optional)" }.into()),
            ),
            (
                "helper",
                Ok(match (meaning, awake) {
                    (false, _) => "not needed without meaning search",
                    (_, true) => "awake",
                    _ => "asleep; it starts with your next message",
                }
                .into()),
            ),
        ];
        let ok = checks.iter().all(|c| c.1.is_ok());
        let lines = checks.map(|(name, r)| match r {
            Ok(x) => format!("ok      {name}: {x}"),
            Err(x) => format!("PROBLEM {name}: {x}"),
        });
        (lines.join("\n"), ok)
    }

    /// Runs a command typed in a terminal. Returns what to print.
    pub fn command(&self, args: &[String], awake: impl Fn() -> bool) -> Res<String> {
        let cmd = args.first().map_or("", String::as_str);
        let slug = args.get(1).map_or("", String::as_str);
        let mut opt = HashMap::new();
        let mut rest = args.iter().skip(2);
        while let Some(a) = rest.next() {
            if let Some(key) = a.strip_prefix("--") {
                opt.insert(key, rest.next().map_or("", String::as_str));
            }
        }
        // A Claude session always acts as Claude. A person's own terminal acts as the person.
        let set = |k| env::var(k).ok().filter(|v| !v.is_empty());
        let session = set("CLAUDE_CODE_SESSION_ID").unwrap_or_default();
        let you = session.is_empty() && set("CLAUDECODE").is_none();
        let get = |k| opt.get(k).copied().unwrap_or("").to_owned();
        let say = Say {
            you,
            session,
            evidence: get("evidence"),
            quote: get("quote"),
            now: None,
        };
        let yours = || {
            if you {
                Ok(())
            } else {
                Err("Only the user can do this, on the Threadline page".to_owned())
            }
        };
        if ["confirm", "refute", "retire", "show"].contains(&cmd) && !you && self.store.exists() {
            self.sync("", now())?;
        }
        match cmd {
            "sync" => self.sync("", now()).map(|()| "Synced".into()),
            "search" => {
                self.sync("", now())?;
                let here = env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                let found = self.recall(&args[1..].join(" "), &Ask { cwd: &here, unverified: true, limit: 8, ..Ask::default() })?;
                let lines: Vec<String> = found.iter().map(|(k, r)| format!("{k} ({}): {}\n  {}", word_for(s(r, "status")), s(r, "title"), cut(&flat(s(r, "body")), 300))).collect();
                Ok(if lines.is_empty() { "Nothing found".into() } else { lines.join("\n") })
            }
            "confirm" => self.confirm(slug, &say),
            "refute" => self.refute(slug, &say),
            "retire" => self.retire(slug, &say),
            "restore" => yours().and_then(|()| self.restore(slug)),
            "pin" => {
                yours()?;
                Ok(if self.pin(slug, !opt.contains_key("off"))? { "pinned" } else { "unpinned" }.into())
            }
            "show" => Ok(render(slug, one(&self.load()?, slug)?)),
            "doctor" => match self.doctor(awake()) {
                (report, true) => Ok(report),
                (report, false) => Err(report),
            },
            "list" => {
                let st = self.load()?;
                let lines: Vec<String> = notes(&st)
                    .filter(|(_, r)| slug == "all" || live(r))
                    .map(|(k, r)| format!("{:<10} {:<10} {k}: {}", word_for(s(r, "status")), s(r, "kind"), cut(s(r, "title"), 100)))
                    .collect();
                Ok(if lines.is_empty() { "No memories yet".into() } else { lines.join("\n") })
            }
            _ => Err("list | search <words> | show | confirm | refute | retire | restore | pin <name> | sync | doctor".into()),
        }
    }
}

fn drop_key(r: &mut Value, key: &str) {
    if let Some(o) = r.as_object_mut() {
        o.shift_remove(key);
    }
}

fn dep_hash(f: &str) -> String {
    fs::read(f).map_or_else(|_| "missing".into(), sha)
}

fn one<'a>(st: &'a Value, slug: &str) -> Res<&'a Value> {
    st["lessons"]
        .get(slug)
        .ok_or_else(|| format!("No memory called {slug}"))
}

/// The first unused name: the given one, then the same with a number.
fn free(st: &Value, name: &str, start: usize) -> String {
    let base = if start == 3 {
        name.strip_suffix("-2").unwrap_or(name)
    } else {
        name
    };
    let mut out = name.to_owned();
    let mut i = start;
    while known(st, &out) {
        out = format!("{base}-{i}");
        i += 1;
    }
    out
}

/// One request is not a habit. A preference sticks only if you said it should last,
/// said it in two different chats, or approved it.
fn enough(r: &Value) -> bool {
    if s(r, "kind") != "preference" || yes(r, "approved") {
        return true;
    }
    let mine = (s(r, "source") == "you").then(|| (s(r, "session"), s(r, "quote")));
    let said: Vec<_> = mine
        .into_iter()
        .chain(
            list(r, "support")
                .iter()
                .map(|x| (s(x, "session"), s(x, "quote"))),
        )
        .collect();
    said.iter().map(|x| x.0).collect::<HashSet<_>>().len() > 1
        || said.iter().any(|x| !x.1.is_empty() && lasting(x.1))
}

fn reject(r: &mut Value, reason: &str, action: &str, note: &str, now: i64) {
    r["prev"] = json!({ "status": r["status"], "reason": r["reason"], "pinned": r["pinned"], "rejected": yes(r, "rejected") });
    set_status(r, "archived", reason);
    r["rejected"] = true.into();
    r["pinned"] = false.into();
    log(r, "you", action, note, now);
}

fn age(r: &mut Value, now: i64) {
    let change = |r: &mut Value, status: &str, reason: &str, action: &str| {
        set_status(r, status, reason);
        log(r, "system", action, reason, now);
    };
    let (kept, reviewed) = (permanent(r), num(r, "reviewed"));
    match s(r, "status") {
        "active" => {
            let moved = r["deps"]
                .as_object()
                .into_iter()
                .flatten()
                .find(|(f, h)| *h != &json!(dep_hash(f)))
                .map(|(f, _)| f.clone());
            let reason = if let Some(f) = moved {
                let name = Path::new(&f)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                format!("{name} changed since this was confirmed")
            } else if !kept && now - reviewed > ttl(s(r, "kind")) {
                format!("Not checked since {}", day(reviewed))
            } else {
                return;
            };
            r["staleAt"] = now.into();
            change(r, "stale", &reason, "outdated");
        }
        "stale"
            if !kept
                && now
                    - if num(r, "staleAt") == 0 {
                        reviewed
                    } else {
                        num(r, "staleAt")
                    }
                    > KEEP_STALE =>
        {
            change(r, "archived", "Outdated and never rechecked", "archived");
        }
        "candidate" | "suspended" if !yes(r, "approved") => {
            let last = list(r, "history")
                .last()
                .map_or(0, |h| num(h, "at"))
                .max(num(r, "created"));
            if now - last > KEEP_CANDIDATE {
                change(r, "archived", "Never confirmed", "archived");
            }
        }
        _ => {}
    }
}

fn note_error(sess: &mut Value, text: &str, now: i64) {
    const SIGNS: [&str; 8] = [
        "error",
        "not found",
        "denied",
        "fail",
        "cannot",
        "invalid",
        "unexpected",
        "no such",
    ];
    let text = redact(text);
    let Some(line) = text.split('\n').map(flat).find(|l| {
        let l = l.to_lowercase();
        SIGNS.iter().any(|x| l.contains(x))
    }) else {
        return;
    };
    let key = sha(text::error_shape(&line));
    if !list(sess, "errors").iter().any(|e| s(e, "key") == key) {
        push(
            sess,
            "errors",
            json!({ "key": key, "text": cut(&line, 200), "at": now }),
        );
    }
    if let Some(all) = sess["errors"].as_array_mut()
        && all.len() > 20
    {
        all.remove(0);
    }
}

fn block(items: &[(String, Value)], max: usize, intro: &str) -> (String, Vec<String>) {
    let clean = |t: &str| flat(t).replace(['<', '>'], "");
    let mut out = format!("<memory>{intro}");
    let mut used = Vec::new();
    for (slug, r) in items {
        let tag = match (s(r, "status"), s(r, "source"), yes(r, "approved")) {
            ("active", "you", _) => "user said",
            ("active", _, true) => "user approved",
            ("active", ..) => "confirmed",
            ("candidate", ..) => "UNVERIFIED",
            _ => "OUTDATED, recheck",
        };
        let when = if num(r, "reviewed") == 0 {
            num(r, "created")
        } else {
            num(r, "reviewed")
        };
        let line = format!("\n- {slug} ({tag}, {}): ", day(when));
        let Some(room) = max
            .checked_sub(len(&out) + len(&line) + 10)
            .filter(|r| *r >= 50)
        else {
            break;
        };
        let (title, body) = (clean(s(r, "title")), clean(s(r, "body")));
        let text = if body.starts_with(&title) {
            title
        } else {
            format!("{title} {body}")
        };
        let share = ((max - 120) / items.len())
            .saturating_sub(len(&line))
            .max(110);
        out += &line;
        out += &cut(&text, room.min(share));
        used.push(slug.clone());
    }
    if used.is_empty() {
        (String::new(), used)
    } else {
        (out + "\n</memory>", used)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_survives_the_file() {
        for text in [
            "plain words",
            "a: b",
            "a:b",
            "#tag",
            "a #tag",
            "- item",
            "-x",
            "ends:",
            "'quoted'",
            "say \"hi\"",
            "both ' and \"",
            "true",
            "no",
            "null",
            "12",
            "1.5e3",
            "0x1f",
            ".inf",
            "حياء",
            "emoji 😀",
            "a\tb",
            "back\\slash",
            "[x]",
            "{x}",
            "@at",
            "`tick`",
            "%",
            "? q",
            "~",
            "---",
            "* star",
            "& and",
            "! bang",
            "| pipe",
            "> more",
            "1_000",
            "2026-12-23",
            "C:\\a\\b",
        ] {
            let r = json!({ "title": text, "body": "B", "kind": "lesson", "quote": text, "status": "active", "dependsOn": [text] });
            let d = parse(&render("n", &r));
            assert_eq!(
                (d.title.as_str(), d.quote.as_str()),
                (flat(text).as_str(), flat(text).as_str()),
                "{text}"
            );
            assert_eq!(
                (d.depends_on, d.body.as_str(), d.kind.as_str()),
                (vec![text.to_owned()], "B", "lesson")
            );
        }
    }

    #[test]
    fn broken_headers_become_plain_text() {
        for text in [
            "no header",
            "---\nbroken: [\n---\nbody",
            "---\n- a list\n---\nbody",
            "---\nnever closed",
        ] {
            let d = parse(text);
            assert_eq!(d.kind, "lesson");
            assert!(!d.title.is_empty());
        }
    }
}

#[cfg(test)]
mod keeping {
    use super::*;

    const NOTE: &str = "---\nname: tabs\ndescription: \"Indent with tabs\"\nextra: kept   # as written\nmetadata:\n  type: feedback\n  kind: preference\n  scope: global\n  status: unverified\n  colour:\n  - blue\n  - green\nqmd:\n  metadata:\n    status: unverified\n    kind: preference\n    scope: global\n    own: 7\nfooter:\n  nested: {a: 1}\n---\n\nIndent with tabs.\n";

    fn record() -> Value {
        json!({ "title": "Indent with tabs", "body": "Indent with tabs.", "kind": "preference",
            "scope": "global", "status": "candidate" })
    }

    #[test]
    fn an_unchanged_note_comes_back_byte_for_byte() {
        assert_eq!(revise(NOTE, "tabs", &record()), NOTE);
        let windows = NOTE.replace('\n', "\r\n");
        assert_eq!(revise(&windows, "tabs", &record()), windows);
    }

    #[test]
    fn a_change_touches_only_what_changed_and_keeps_the_qmd_block_in_step() {
        let mut r = record();
        r["status"] = "active".into();
        let expected = NOTE
            .replace(
                "status: unverified\n  colour",
                "status: confirmed\n  colour",
            )
            .replace("    status: unverified", "    status: confirmed");
        // node_type is added whenever the header is rewritten anyway.
        let got = revise(NOTE, "tabs", &r).replace("\n  node_type: memory", "");
        assert_eq!(got, expected);
        r["scope"] = "project".into();
        r["kind"] = "lesson".into();
        let got = revise(NOTE, "tabs", &r);
        for line in [
            "\n    scope: project\n",
            "\n    kind: lesson\n",
            "\n    own: 7\n",
            "\nextra: kept   # as written\n",
            "  - green\n",
            "\n  nested: {a: 1}\n",
        ] {
            assert!(got.contains(line), "{line:?} in {got}");
        }
        assert_eq!(revise(&got, "tabs", &r), got);
    }

    #[test]
    fn a_note_without_a_qmd_block_is_not_given_one() {
        let plain = "---\ndescription: Indent with tabs\nmine: yes\n---\n\nIndent with tabs.\n";
        let got = revise(plain, "tabs", &record());
        assert!(
            got.contains("status: unverified") && got.contains("mine: yes"),
            "{got}"
        );
        assert!(!got.contains("qmd"), "{got}");
    }

    #[test]
    fn numbers_survive_a_round_trip() {
        let written = r#"{"created":1766499999999.2817,"reviewed":1766499999999.2817}"#;
        let read: Value = serde_json::from_str(written).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), written);
    }

    #[test]
    fn tidying_adds_no_empty_keys() {
        let mut r = record();
        scrub(&mut r);
        for key in ["support", "confirms", "history"] {
            assert!(r.get(key).is_none(), "{key}");
        }
    }
}
