//! Runs on every message, so it has to be quick. The notes are read and judged right here. Only meaning
//! search, which is optional, asks a helper that keeps the language model warm, and gives up quickly:
//! a slow or missing helper must never hold up a conversation.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, fs, io};
use threadline::engine::{Brain, Engine, Near};
use threadline::redact;

pub fn run() {
    let mut input = Vec::new();
    if io::stdin().read_to_end(&mut input).is_err() {
        return;
    }
    let Ok(event) = serde_json::from_slice::<Value>(&input) else {
        return;
    };
    let Ok(engine) = Engine::new() else {
        return;
    };
    if event["hook_event_name"] == "PostToolUse" {
        let file = event["tool_input"]["file_path"].as_str().unwrap_or("");
        return clean_note(&engine.store, Path::new(file));
    }
    let helper = Helper(&engine.store);
    let meaning = engine.qmd().is_some();
    if meaning && event["hook_event_name"] != "SessionEnd" && !awake(&engine.store) {
        start_helper();
    }
    let brain = meaning.then_some(&helper as &dyn Brain);
    match engine.hook(&event, brain) {
        // INFALLIBLE: if the reader has gone there is nobody left to tell.
        Ok(reply) => drop(io::stdout().write_all(reply.as_bytes())),
        Err(problem) if env::var_os("THREADLINE_DEBUG").is_some() => eprintln!("{problem}"),
        Err(_) => {}
    }
}

struct Helper<'a>(&'a Path);

impl Brain for Helper<'_> {
    fn similar(&self, text: &str) -> Option<Near> {
        let reply = ask(self.0, &json!({ "similar": text }))?;
        let near = reply["near"].as_object()?;
        Some(
            near.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                .collect(),
        )
    }
    fn correction(&self, text: &str, plain: bool) -> bool {
        ask(self.0, &json!({ "correction": text, "plain": plain }))
            .and_then(|r| r["wrong"].as_bool())
            .unwrap_or(plain)
    }
}

/// How close each note is to a search on the page. The page asks with no text when the search opens, which
/// wakes the helper; until it is ready the page finds by words alone.
pub fn near(store: &Path, text: &str) -> Option<Near> {
    if text.is_empty() {
        if !awake(store) {
            start_helper();
        }
        return None;
    }
    Helper(store).similar(text)
}

/// Whether the meaning helper is running and answers.
pub fn awake(store: &Path) -> bool {
    ask(store, &json!({})).is_some()
}

fn ask(store: &Path, question: &Value) -> Option<Value> {
    let info: Value =
        serde_json::from_slice(&fs::read(store.join(".state").join("helper.json")).ok()?).ok()?;
    let port = u16::try_from(info["port"].as_u64()?).ok()?;
    let mut link = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(60),
    )
    .ok()?;
    link.set_read_timeout(Some(Duration::from_millis(250)))
        .ok()?;
    link.write_all(format!("{}\n{question}", info["token"].as_str()?).as_bytes())
        .ok()?;
    link.shutdown(Shutdown::Write).ok()?;
    let mut reply = Vec::new();
    link.read_to_end(&mut reply).ok()?;
    // The helper ends every full answer with a zero byte, so a cut-off one is never used.
    (reply.pop() == Some(0)).then(|| serde_json::from_slice(&reply).ok())?
}

pub fn tool(name: &str) -> Option<PathBuf> {
    let path = env::current_exe()
        .ok()?
        .parent()?
        .parent()?
        .join("app")
        .join(name);
    path.exists().then_some(path)
}

/// The Node.js that setup checked. Programs opened from the Dock or a menu may not have it on their PATH.
fn node() -> PathBuf {
    let saved = || {
        let exe = env::current_exe().ok()?;
        let config = fs::read(exe.parent()?.parent()?.join("config.json")).ok()?;
        let config: Value = serde_json::from_slice(&config).ok()?;
        Some(PathBuf::from(config["node"].as_str()?)).filter(|p| p.exists())
    };
    saved().unwrap_or_else(|| "node".into())
}

fn start_helper() {
    if env::var_os("THREADLINE_NO_HELPER").is_some() {
        return;
    }
    let Some(script) = tool("helper.mjs") else {
        return;
    };
    let mut start = Command::new(node());
    start
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        const NEW_GROUP: u32 = 0x0000_0200;
        start.creation_flags(NO_WINDOW | NEW_GROUP);
        keep_output_private();
    }
    // Its own group, so it is not stopped together with the hook that started it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut start, 0);
    let _ = start.spawn();
}

/// Removes passwords and keys the moment a note is written.
fn clean_note(store: &Path, file: &Path) {
    let same = |a: &Path, b: &Path| {
        fs::canonicalize(a)
            .ok()
            .zip(fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
    };
    if file
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("md"))
        || !file.parent().is_some_and(|p| same(p, store))
    {
        return;
    }
    let Ok(text) = fs::read_to_string(file) else {
        return;
    };
    let (clean, count) = redact(&text);
    if count > 0 && fs::write(file, clean).is_ok() {
        print!(
            r#"{{"hookSpecificOutput":{{"hookEventName":"PostToolUse","additionalContext":"A password or key was removed from this memory note. Never save credentials."}}}}"#
        );
    }
}

/// Without this the helper would inherit our output pipe and keep it open, and Claude would wait for it to close.
#[cfg(windows)]
fn keep_output_private() {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    const INHERIT: u32 = 1;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetHandleInformation(handle: RawHandle, mask: u32, flags: u32) -> i32;
    }
    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: these are this process's own standard handles, open until it exits. The call only clears a flag,
        // reads no memory through the handle, and reports a missing or invalid handle by returning 0.
        unsafe { SetHandleInformation(handle, INHERIT, 0) };
    }
}
