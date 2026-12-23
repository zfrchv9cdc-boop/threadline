//! A private page on this computer for reading and correcting what Claude remembers.
//! Listens on 127.0.0.1 only, needs a per-launch token, and closes itself when no page is open.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use crate::hook;
use crate::serena::Helper;
use threadline::engine::{self as e, Engine, Say, list, notes, num, s, yes};
use threadline::{text, wording};

const HTML: &str = include_str!("../app/ui.html");
const FONT: &[u8] = include_bytes!("../app/familjen.woff2");
const MAX_BODY: usize = 60_000;
const AGAIN: &str = "Please open Threadline again";

struct Page {
    engine: Mutex<(Engine, Option<BTreeSet<String>>)>,
    token: String,
    port: u16,
    tickets: Mutex<Vec<(String, Instant)>>,
    last: Mutex<Instant>,
    helper: Helper,
    store: PathBuf,
}

struct Reply {
    code: u16,
    kind: &'static str,
    body: Vec<u8>,
    nonce: String,
}

/// A panic elsewhere cannot leave the notes half changed, because files are only ever replaced whole.
fn hold<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn secret() -> Result<String, String> {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes
        .iter()
        .map(|b| char::from(LETTERS[usize::from(b & 63)]))
        .collect())
}

/// Takes the same time whether the first or the last letter is wrong.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}

pub fn open(args: &[String]) -> Result<(), String> {
    let quiet = args.iter().any(|a| a == "--no-open");
    let engine = Engine::new()?;
    let run = engine.state().join("ui.json");
    let build = build();
    // Already running: just bring up another window. One left by another version is replaced instead: it
    // still shows its own old page, and closes when it sees that the file is no longer its own.
    if let Some((port, code)) = fs::read(&run).ok().and_then(|f| another(&f, &build)) {
        show(port, &code, quiet);
        return Ok(());
    }
    let idle = env::var("THREADLINE_UI_IDLE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(Duration::from_secs(600), Duration::from_millis);
    let wanted = env::var("THREADLINE_UI_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(0);
    let listener = TcpListener::bind(("127.0.0.1", wanted))
        .map_err(|e| format!("The page could not start: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let page = Arc::new(Page {
        helper: Helper::new(&engine.home),
        store: engine.store.clone(),
        engine: Mutex::new((engine, None)),
        token: secret()?,
        port,
        tickets: Mutex::default(),
        last: Mutex::new(Instant::now()),
    });
    let pid = std::process::id();
    if let Some(folder) = run.parent() {
        e::private_folder(folder).map_err(|e| e.to_string())?;
    }
    e::write_atomic(
        &run,
        &json!({ "port": port, "token": page.token, "pid": pid, "build": build }).to_string(),
        false,
    )
    .map_err(|e| e.to_string())?;
    show(port, &page.ticket()?, quiet);

    let serving = Arc::clone(&page);
    thread::spawn(move || {
        for link in listener.incoming().flatten() {
            let page = Arc::clone(&serving);
            thread::spawn(move || page.answer(link));
        }
    });
    // Also closes when its file is gone, which is how `threadline remove` tells it to stop.
    loop {
        thread::sleep(idle.min(Duration::from_secs(15)));
        let mine = fs::read(&run)
            .ok()
            .and_then(|f| serde_json::from_slice::<Value>(&f).ok())
            .is_some_and(|r| r["pid"] == pid);
        if mine && hold(&page.last).elapsed() < idle {
            continue;
        }
        if mine {
            let _ = fs::remove_file(&run);
        }
        return Ok(());
    }
}

/// Tells one build of this program from another, even when both have the same version number.
fn build() -> String {
    env::current_exe()
        .and_then(fs::read)
        .map(|program| format!("{:x}", Sha256::digest(program)))
        .unwrap_or_default()
}

/// Asks a page that is already running, from this same build, for a new one-time code.
fn another(file: &[u8], build: &str) -> Option<(u16, String)> {
    let r: Value = serde_json::from_slice(file).ok()?;
    if s(&r, "build") != build {
        return None;
    }
    let port = u16::try_from(r["port"].as_u64()?).ok()?;
    let mut link =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300))
            .ok()?;
    link.set_read_timeout(Some(Duration::from_millis(800)))
        .ok()?;
    let ask = format!(
        "POST /api/ticket HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Token: {}\r\nContent-Length: 0\r\n\r\n",
        s(&r, "token")
    );
    link.write_all(ask.as_bytes()).ok()?;
    let mut reply = String::new();
    link.read_to_string(&mut reply).ok()?;
    let (head, body) = reply.split_once("\r\n\r\n")?;
    let body: Value = serde_json::from_str(body).ok()?;
    head.starts_with("HTTP/1.1 200")
        .then(|| Some((port, body["ticket"].as_str()?.to_owned())))?
}

fn show(port: u16, code: &str, quiet: bool) {
    let url = format!("http://127.0.0.1:{port}/#{code}");
    if quiet {
        println!("{url}");
        return;
    }
    let edge = [
        "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
        "C:/Program Files/Microsoft/Edge/Application/msedge.exe",
    ]
    .into_iter()
    .find(|p| cfg!(windows) && fs::exists(p).unwrap_or(false));
    let mut c = if let Some(edge) = edge {
        let mut c = Command::new(edge);
        c.args([&format!("--app={url}"), "--window-size=1240,860"]);
        c
    } else if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", &url]);
        c
    } else {
        let mut c = Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        });
        c.arg(&url);
        c
    };
    if c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_err()
    {
        println!("Open this address in your browser within a minute: {url}");
    }
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|h| h.0 == name)
            .map_or("", |h| &h.1)
    }
}

/// Reads one request, or says which error to answer with.
fn read(link: &TcpStream) -> Result<Request, u16> {
    let mut from = BufReader::new(link.take(16_384));
    let mut line = || -> Result<String, u16> {
        let mut l = String::new();
        from.read_line(&mut l).map_err(|_| 400u16)?;
        l.ends_with('\n')
            .then(|| l.trim_end().to_owned())
            .ok_or(400)
    };
    let start = line()?;
    let mut parts = start.split(' ');
    let (method, url) = (
        parts.next().unwrap_or("").to_owned(),
        parts.next().ok_or(400u16)?,
    );
    let path = url.split('?').next().unwrap_or("").to_owned();
    let mut headers = Vec::new();
    loop {
        let l = line()?;
        if l.is_empty() {
            break;
        }
        let (name, value) = l.split_once(':').ok_or(400u16)?;
        headers.push((name.to_lowercase(), value.trim().to_owned()));
    }
    let mut request = Request {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    let size = match request.header("content-length") {
        "" => 0,
        n => n.parse::<usize>().map_err(|_| 400u16)?,
    };
    if size > MAX_BODY {
        // Closing while the browser is still sending would hide the answer, so take in the rest first.
        let left = size.saturating_sub(from.buffer().len()).min(4_000_000);
        let _ = io::copy(&mut link.take(left as u64), &mut io::sink());
        return Err(413);
    }
    let have = from.buffer().len().min(size);
    request.body.extend_from_slice(&from.buffer()[..have]);
    let mut rest = vec![0; size - have];
    let mut link = link;
    link.read_exact(&mut rest).map_err(|_| 400u16)?;
    request.body.extend(rest);
    Ok(request)
}

impl Page {
    /// The address is visible to other programs, so it carries a code that works once, not the key itself.
    fn ticket(&self) -> Result<String, String> {
        let t = secret()?;
        hold(&self.tickets).push((t.clone(), Instant::now() + Duration::from_secs(60)));
        Ok(t)
    }

    fn redeem(&self, code: &str) -> bool {
        let mut all = hold(&self.tickets);
        let good = all
            .iter()
            .any(|(t, until)| same(t, code) && *until > Instant::now());
        all.retain(|(t, until)| !same(t, code) && *until > Instant::now());
        good
    }

    fn answer(&self, mut link: TcpStream) {
        let wait = Some(Duration::from_secs(5));
        if link
            .set_read_timeout(wait)
            .and(link.set_write_timeout(wait))
            .is_err()
        {
            return;
        }
        let reply = match read(&link) {
            Ok(r) => self.reply(&r),
            Err(413) => said(413, &json!({ "error": "That is too long" })),
            Err(code) => said(code, &json!({ "error": "Not understood" })),
        };
        let _ = send(&mut link, &reply);
    }

    fn reply(&self, r: &Request) -> Reply {
        let error = |code, text: &str| said(code, &json!({ "error": text }));
        let me = format!("127.0.0.1:{}", self.port);
        let origin = r.header("origin");
        if r.header("host") != me || !(origin.is_empty() || origin == format!("http://{me}")) {
            return error(403, "Not allowed");
        }
        let (method, path) = (r.method.as_str(), r.path.as_str());
        match (method, path) {
            ("GET", "/") => {
                let Ok(nonce) = secret() else {
                    return error(500, "Something went wrong. Nothing was changed");
                };
                return Reply {
                    code: 200,
                    kind: "text/html; charset=utf-8",
                    body: HTML.replace("__NONCE__", &nonce).into(),
                    nonce,
                };
            }
            ("GET", "/familjen.woff2") => {
                return Reply {
                    code: 200,
                    kind: "font/woff2",
                    body: FONT.into(),
                    nonce: String::new(),
                };
            }
            ("POST", "/api/enter") => {
                return if self.redeem(r.header("x-ticket")) {
                    said(200, &json!({ "token": self.token }))
                } else {
                    error(401, AGAIN)
                };
            }
            _ if !path.starts_with("/api/") => return error(404, "Not found"),
            _ if !same(r.header("x-token"), &self.token) => return error(401, AGAIN),
            _ => {}
        }
        *hold(&self.last) = Instant::now();
        // The code helper's own messages are written for the page, so they are passed on.
        let helper = |result: Result<Value, String>, code| match result {
            Ok(v) => said(200, &v),
            Err(problem) => error(code, &problem),
        };
        let result = match (method, path) {
            ("GET", "/api/ping") => Ok(json!({ "ok": true })),
            ("GET", "/api/stamp") => Ok(json!({ "stamp": stamp(&self.store) })),
            ("GET", "/api/helper") => return helper(self.helper.state(), 500),
            ("POST", "/api/helper") => {
                let ask = serde_json::from_slice::<Value>(&r.body).unwrap_or_default();
                return match (ask["folder"].as_str(), ask["on"].as_bool()) {
                    (Some(folder), Some(on)) => helper(self.helper.set(folder, on), 400),
                    _ => error(400, "Unknown action"),
                };
            }
            ("POST", "/api/pick") => return helper(self.helper.pick(), 400),
            ("POST", "/api/ticket") => self.ticket().map(|t| json!({ "ticket": t })),
            ("GET", "/api/data") => self.view(),
            ("POST", "/api/find") => {
                let ask = serde_json::from_slice::<Value>(&r.body).unwrap_or_default();
                let on = hold(&self.engine).0.qmd().is_some();
                Ok(
                    json!({ "on": on, "near": on.then(|| hook::near(&self.store, s(&ask, "text"))).flatten() }),
                )
            }
            ("POST", "/api/do") => {
                let Ok(ask) = serde_json::from_slice::<Value>(&r.body) else {
                    return error(400, "Not understood");
                };
                match self.act(&ask) {
                    Ok(result) => self.view().map(|mut v| {
                        v["result"] = result;
                        v
                    }),
                    Err(problem) => return error(400, &problem),
                }
            }
            _ => return error(404, "Not found"),
        };
        result.map_or_else(
            |problem| {
                eprintln!("{problem}");
                error(500, "Something went wrong. Nothing was changed")
            },
            |v| said(200, &v),
        )
    }

    fn act(&self, ask: &Value) -> Result<Value, String> {
        let hold = hold(&self.engine);
        let engine = &hold.0;
        let slug = s(ask, "slug");
        match s(ask, "action") {
            "save" => {
                let saved = engine.save(ask)?;
                if !s(ask, "moment").is_empty() {
                    engine.dismiss(s(ask, "moment"))?;
                }
                Ok(saved.into())
            }
            "approve" => engine.confirm(slug, &Say::you()).map(Value::from),
            "reject" => engine.refute(slug, &Say::you()).map(Value::from),
            "delete" => engine.retire(slug, &Say::you()).map(Value::from),
            "undo" => engine.undo(slug).map(Value::from),
            "restore" => engine.restore(slug).map(Value::from),
            "pin" => engine.pin(slug, yes(ask, "on")).map(Value::from),
            "purge" => engine.purge(slug).map(|()| Value::Null),
            "dismiss" => engine.dismiss(s(ask, "key")).map(|()| Value::Null),
            _ => Err("Unknown action".into()),
        }
    }

    fn view(&self) -> Result<Value, String> {
        let mut hold = hold(&self.engine);
        let (engine, known) = &mut *hold;
        engine.sync("", e::now())?;
        let st = engine.load()?;
        let label = |id: &str| -> Value {
            if id.is_empty() {
                return Value::Null;
            }
            let chat = engine.chat(id);
            if !chat.found {
                return json!({ "found": false });
            }
            let first = chat
                .prompts
                .iter()
                .map(|p| text::trim(p))
                .find(|p| text::len(p) > 12)
                .or(chat.prompts.first().map(String::as_str))
                .unwrap_or("");
            let folder = if e::temporary(&chat.cwd) {
                ""
            } else {
                chat.cwd
                    .rsplit(['/', '\\'])
                    .find(|p| !p.is_empty())
                    .unwrap_or("")
            };
            json!({ "found": true, "first": if e::has_secret(first) { String::new() } else { text::cut(&text::flat(first), 90) }, "project": folder })
        };
        let or = |v: &Value, other: Value| if v.is_null() { other } else { v.clone() };
        let items: Vec<Value> = notes(&st)
            .map(|(slug, r)| {
                let you = s(r, "source") == "you";
                let said = if you || s(r, "quote").is_empty() { None } else { Some(engine.verify_quote(s(r, "session"), s(r, "quote"), None)) };
                let with_label = |key: &str, field: &str| -> Value {
                    list(r, key).iter().map(|x| json!({ "at": x["at"], field: or(&x[field], "".into()), "session": label(s(x, "session")) })).collect()
                };
                let mut out = Map::new();
                for key in ["project", "reason", "plain", "mistake", "suggests", "note"] {
                    out.insert(key.into(), or(&r[key], "".into()));
                }
                for key in ["status", "kind", "scope", "title", "body", "evidence", "source", "created"] {
                    out.insert(key.into(), r[key].clone());
                }
                for key in ["pinned", "redacted", "approved", "manual"] {
                    out.insert(key.into(), yes(r, key).into());
                }
                let expires = if s(r, "status") == "active" && !e::permanent(r) { num(r, "reviewed") + e::ttl(s(r, "kind")) } else { 0 };
                for (key, value) in [
                    ("slug", json!(slug)),
                    ("when", or(&r["when"], json!([]))),
                    ("once", (s(r, "status") == "candidate" && s(r, "kind") == "preference" && you).into()),
                    ("lasting", (you && wording::lasting(s(r, "quote"))).into()),
                    ("again", with_label("support", "quote")),
                    ("quote", if you || said == Some(true) { r["quote"].clone() } else { "".into() }),
                    ("unproven", (said == Some(false)).into()),
                    ("reworded", (said == Some(true)).into()),
                    ("reviewed", num(r, "reviewed").into()),
                    ("expires", expires.into()),
                    ("always", (num(r, "indexed") != 0).into()),
                    ("replaces", or(&r["supersedes"], json!([]))),
                    ("confirms", with_label("confirms", "evidence")),
                    ("session", label(s(r, "session"))),
                    ("history", or(&r["history"], json!([]))),
                ] {
                    out.insert(key.into(), value);
                }
                out.into()
            })
            .collect();
        let moments: Vec<Value> = list(&st, "moments").iter().map(|m| json!({ "key": m["key"], "quote": m["quote"], "at": m["at"], "session": label(s(m, "session")) })).collect();
        let mut projects = known.get_or_insert_with(|| projects(engine)).clone();
        projects.extend(
            notes(&st)
                .map(|(_, r)| s(r, "project").to_owned())
                .filter(|p| !p.is_empty()),
        );
        Ok(
            json!({ "items": items, "moments": moments, "repeats": st["repeats"], "projects": projects }),
        )
    }
}

/// A short mark that changes whenever a note is added, edited or removed, so an open page knows to
/// refresh. It only looks at file names, sizes and times; it never reads a note.
fn stamp(store: &Path) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let notes = fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"));
    let mut seen: Vec<_> = notes
        .chain([store.join(".state").join("state.json")])
        .filter_map(|p| {
            fs::metadata(&p)
                .ok()
                .map(|m| (p, m.len(), m.modified().ok()))
        })
        .collect();
    seen.sort();
    let mut hash = DefaultHasher::new();
    seen.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn projects(engine: &Engine) -> BTreeSet<String> {
    let files = |d: PathBuf| {
        fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
    };
    files(engine.claude.join("projects"))
        .flat_map(|d| {
            files(d)
                .filter(|f| f.extension().is_some_and(|x| x == "jsonl"))
                .take(3)
                .collect::<Vec<_>>()
        })
        .filter_map(|f| Some(engine.chat(f.file_stem()?.to_str()?).cwd.clone()))
        .filter(|c| !c.is_empty() && !e::temporary(c))
        .collect()
}

fn said(code: u16, body: &Value) -> Reply {
    Reply {
        code,
        kind: "application/json; charset=utf-8",
        body: body.to_string().into(),
        nonce: String::new(),
    }
}

fn send(link: &mut TcpStream, r: &Reply) -> io::Result<()> {
    let policy = if r.nonce.is_empty() {
        "script-src 'none'; style-src 'none'".to_owned()
    } else {
        format!("script-src 'nonce-{0}'; style-src 'nonce-{0}'", r.nonce)
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: default-src 'none'; {policy}; font-src 'self'; img-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        r.code,
        if r.code == 200 { "OK" } else { "Error" },
        r.kind,
        r.body.len()
    );
    link.write_all(head.as_bytes())?;
    link.write_all(&r.body)?;
    link.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_changes_with_the_notes_only() {
        let dir = env::temp_dir().join(format!("threadline-stamp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let empty = stamp(&dir);
        fs::write(dir.join("a.md"), "one").unwrap();
        let one = stamp(&dir);
        assert_ne!(empty, one);
        assert_eq!(one, stamp(&dir));
        fs::write(dir.join("unrelated.txt"), "x").unwrap();
        assert_eq!(one, stamp(&dir));
        fs::write(dir.join("a.md"), "longer").unwrap();
        assert_ne!(one, stamp(&dir));
        fs::remove_file(dir.join("a.md")).unwrap();
        assert_eq!(empty, stamp(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
