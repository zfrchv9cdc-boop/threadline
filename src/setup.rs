//! Installs and removes Threadline for one person. It changes Claude Code's settings file, so it is careful:
//! it stops when it does not understand the file, saves a copy first, and touches only its own entries.

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io};
use threadline::engine::{full_path, read_config, same_folder};

type Done<T = ()> = Result<T, String>;

const PROGRAM: &str = if cfg!(windows) {
    "threadline.exe"
} else {
    "threadline"
};
const FOLDER_SETTING: &str = "autoMemoryDirectory";
/// Event, when it applies, seconds allowed, and whether Claude carries on without waiting.
const HOOKS: [(&str, Option<&str>, u32, bool); 6] = [
    ("UserPromptSubmit", None, 3, false),
    ("PostToolUseFailure", None, 3, false),
    ("PostToolUse", Some("Write|Edit"), 3, false),
    ("SessionStart", Some("compact"), 3, false),
    ("SessionStart", Some("startup|resume|clear"), 120, true),
    ("SessionEnd", None, 10, false),
];

struct Places {
    home: PathBuf,
    root: PathBuf,
    notes: PathBuf,
    /// The notes are in a folder you named, not in Threadline's own. It is never deleted.
    yours: bool,
    /// Claude's setting already pointed at that folder before setup, so removing leaves it.
    keep_setting: bool,
    settings: PathBuf,
    projects: PathBuf,
}

fn places() -> Done<Places> {
    let home = env::home_dir().ok_or("Could not find your home folder")?;
    if home.to_string_lossy().contains(['"', '$', '`']) {
        return Err(
            "Your home folder's name has a character that setup cannot handle safely (\", $ or `)"
                .into(),
        );
    }
    let claude =
        env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| home.join(".claude"), PathBuf::from);
    let root = home.join(".threadline");
    let config = read_config(&home);
    let own = root.join("memory");
    let notes = config["notes"]
        .as_str()
        .filter(|n| !n.is_empty())
        .map_or_else(|| own.clone(), PathBuf::from);
    Ok(Places {
        yours: !same_folder(&home, &notes.to_string_lossy(), &own),
        keep_setting: config["keep_folder_setting"] == true,
        notes,
        // Follows a link, so a settings file kept in a dotfiles folder stays there.
        settings: fs::canonicalize(claude.join("settings.json"))
            .map_or_else(|_| claude.join("settings.json"), |p| plain(&p)),
        projects: claude.join("projects"),
        root,
        home,
    })
}

/// The folder named with `--notes`. It has to exist, and cannot be one that removing would delete.
fn chosen_notes(at: &Places, given: &str) -> Done<PathBuf> {
    let folder = std::path::absolute(full_path(&at.home, given))
        .map_err(|e| format!("--notes {given}: {e}"))?;
    let real = fs::canonicalize(&folder)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| format!("--notes needs a folder that already exists, not {given}"))?;
    let own = at.root.join("memory");
    if same_folder(&at.home, &folder.to_string_lossy(), &own) {
        return Ok(own);
    }
    if fs::canonicalize(&at.root).is_ok_and(|root| real.starts_with(root))
        || folder.starts_with(&at.root)
    {
        return Err(format!(
            "The notes folder cannot be inside {}, apart from its \"memory\" folder",
            at.root.display()
        ));
    }
    Ok(folder)
}

pub fn install(args: &[String]) -> Done {
    let (mut dry, mut meaning, mut shortcut, mut qmd) = (false, false, false, None);
    let (mut notes, mut serena) = (None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" => dry = true,
            "--meaning-search" => meaning = true,
            "--desktop-shortcut" => shortcut = true,
            "--notes" => notes = Some(args.next().ok_or("--notes needs a folder")?),
            "--serena" => serena = Some(args.next().ok_or("--serena needs a folder")?),
            "--qmd" => {
                qmd = Some(PathBuf::from(args.next().ok_or("--qmd needs a folder")?));
                meaning = true;
            }
            other => return Err(format!("Unknown option: {other}")),
        }
    }
    let mut at = places()?;
    let from = source()?;
    let old = read_settings(&at.settings)?;
    let mut new = old.clone().unwrap_or_else(|| json!({}));
    if let Some(given) = notes {
        let folder = chosen_notes(&at, given)?;
        // Running setup again keeps what was noted about the setting the first time.
        let again = folder == at.notes && at.root.join("config.json").exists();
        at.yours = folder != at.root.join("memory");
        at.keep_setting = if again {
            at.keep_setting
        } else {
            at.yours && new[FOLDER_SETTING].is_string()
        };
        at.notes = folder;
    }
    let serena = serena
        .map(|given| {
            let folder = std::path::absolute(full_path(&at.home, given)).ok();
            folder.filter(|f| crate::serena::found(f)).ok_or_else(|| {
                format!("Serena was not found in {given}. It needs bin/serena.exe and serena-home/serena.ps1 (Windows only)")
            })
        })
        .transpose()?;
    connect(&mut new, &hook_command(&at.root), &at)?;
    // Only meaning search needs Node.js, because QMD does.
    let extra = if meaning {
        Some((check_node()?, find_qmd(qmd)?))
    } else {
        None
    };

    if at.yours {
        println!("Program:            {}", at.root.display());
        println!(
            "Notes:              {} (your folder; removing never deletes it)",
            at.notes.display()
        );
    } else {
        println!("Program and notes:  {}", at.root.display());
    }
    if let Some(folder) = &serena {
        println!("Code helper:        Serena in {}", folder.display());
    }
    println!(
        "Claude settings:    {} (a copy is saved before any change)",
        at.settings.display()
    );
    println!(
        "  adds 6 hooks, and tells Claude to keep its automatic notes in {}",
        at.notes.display()
    );
    let earlier = earlier_notes(&at.projects);
    if earlier > 0 {
        println!(
            "\nClaude already has its own notes for {earlier} project(s). They are not moved, changed or deleted,"
        );
        println!(
            "but Claude will not read them while Threadline is installed. Removing it brings them back."
        );
    }
    if extra.is_some() {
        println!(
            "Meaning search:     QMD may download a language model of about 300 MB from Hugging Face"
        );
    }
    if dry {
        println!("\nNothing was changed.");
        return Ok(());
    }

    copy_program(&from, &at.root).map_err(|e| format!("Could not copy the program: {e}"))?;
    fs::create_dir_all(&at.notes).map_err(|e| format!("Could not create the notes folder: {e}"))?;
    private(&at.root);
    if at.yours {
        configure(&at.root, "notes", Some(slashes(&at.notes).into()))?;
        configure(
            &at.root,
            "keep_folder_setting",
            Some(at.keep_setting.into()),
        )?;
    } else {
        configure(&at.root, "notes", None)?;
        configure(&at.root, "keep_folder_setting", None)?;
        private(&at.notes);
    }
    if let Some(folder) = serena {
        configure(&at.root, "serena", Some(slashes(&folder).into()))?;
    }
    if let Some((node, qmd)) = extra {
        configure(&at.root, "node", Some(node.into()))?;
        turn_on_meaning(&at.root, &qmd)?;
    }
    let ready = Command::new(at.root.join("bin").join(PROGRAM))
        .arg("sync")
        .stderr(Stdio::inherit())
        .output();
    // It has to have answered: ending without an error is not proof that it did anything.
    if !ready.is_ok_and(|r| r.status.success() && r.stdout.starts_with(b"Synced")) {
        return Err(
            "The program did not start correctly, so Claude's settings were left as they were"
                .into(),
        );
    }
    if old.as_ref() != Some(&new) {
        if old.is_some() {
            println!(
                "\nSaved your old settings as {}",
                back_up(&at.settings)?.display()
            );
        }
        write_settings(&at.settings, &new)?;
    }
    if shortcut {
        desktop_shortcut(&at.root, true)?;
    }
    println!("\nReady. Start a new Claude Code chat to use it.");
    println!(
        "To see what is remembered:  \"{}\" open",
        at.root.join("bin").join(PROGRAM).display()
    );
    Ok(())
}

pub fn remove(args: &[String]) -> Done {
    let erase = match args {
        [] => false,
        [a] if a == "--erase-memories" => true,
        _ => return Err("The only option for remove is --erase-memories".into()),
    };
    let at = places()?;
    if let Some(old) = read_settings(&at.settings)? {
        let mut new = old.clone();
        disconnect(&mut new, &at);
        let copies = copies(&at.settings);
        if new != old {
            // Only needed if something goes wrong here. It still has our entries in it, so it does not stay.
            let safety = back_up(&at.settings)?;
            if new == json!({}) && copies.is_empty() {
                gone(fs::remove_file(&at.settings))?; // there was no settings file before setup
            } else {
                write_settings(&at.settings, &new)?;
            }
            gone(fs::remove_file(safety))?;
        }
        for copy in copies {
            println!(
                "A copy of your settings from before setup is still here. Delete it if you do not need it: {}",
                copy.display()
            );
        }
    }
    println!("Claude Code no longer uses Threadline.");
    desktop_shortcut(&at.root, false)?;
    // The helper and the page close by themselves within half a minute once these files are gone.
    gone(fs::remove_file(at.notes.join(".state").join("helper.json")))?;
    gone(fs::remove_file(at.notes.join(".state").join("ui.json")))?;
    gone(fs::remove_dir_all(at.root.join("app")))?;
    gone(fs::remove_file(at.root.join("config.json")))?;
    // Only Threadline's own folder is ever erased, never one you named with --notes.
    if erase {
        gone(fs::remove_dir_all(at.root.join("memory")))?;
    }
    if erase && at.yours {
        println!(
            "Your notes in {} were not erased, because setup did not create that folder.",
            at.notes.display()
        );
    } else if erase {
        println!("Your notes were erased. Your saved Claude chats were not changed.");
    } else if at.notes.exists() {
        println!("Your notes are still in {}", at.notes.display());
    }
    // Windows does not let a running program delete itself.
    if fs::remove_dir_all(at.root.join("bin")).is_err() && at.root.join("bin").exists() {
        println!(
            "One small program file is left. You can now delete {}",
            at.root.join("bin").display()
        );
    }
    let _ = fs::remove_dir(&at.root); // only succeeds when nothing is left inside
    Ok(())
}

// ---------- Claude Code's settings ----------

fn read_settings(file: &Path) -> Done<Option<Value>> {
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Could not read {}: {e}", file.display())),
    };
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(v @ Value::Object(_)) => Ok(Some(v)),
        _ => Err(format!(
            "{} is not plain JSON, so nothing was changed. Fix that file first",
            file.display()
        )),
    }
}

fn write_settings(file: &Path, value: &Value) -> Done {
    let fail = |e: io::Error| format!("Could not save {}: {e}", file.display());
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(fail)?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    let draft = file.with_extension("json.threadline-new");
    fs::write(&draft, text).map_err(fail)?;
    if let Ok(was) = fs::metadata(file) {
        let _ = fs::set_permissions(&draft, was.permissions());
    }
    fs::rename(&draft, file).map_err(fail)
}

fn back_up(file: &Path) -> Done<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let copy = file.with_extension(format!("json.before-threadline-{now}"));
    fs::copy(file, &copy).map_err(|e| {
        format!("Could not save a copy of your settings, so nothing was changed: {e}")
    })?;
    Ok(copy)
}

/// The copies that setup saved earlier.
fn copies(file: &Path) -> Vec<PathBuf> {
    let all = file.parent().and_then(|d| fs::read_dir(d).ok());
    all.into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .starts_with("settings.json.before-threadline-")
            })
        })
        .collect()
}

/// Windows writes a full path as `\\?\C:\...`, which confuses people and some programs.
fn plain(p: &Path) -> PathBuf {
    let text = p.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.into(),
        _ => p.to_path_buf(),
    }
}

fn ours(hook: &Value) -> bool {
    hook["command"]
        .as_str()
        .is_some_and(|c| slashes(Path::new(c)).contains("/.threadline/bin/threadline"))
}

/// Whether Claude's notes setting means our notes folder. A folder you named may be spelled any way.
fn is_notes(setting: &str, at: &Places) -> bool {
    if at.yours {
        same_folder(&at.home, setting, &at.notes)
    } else {
        slashes(Path::new(setting)) == slashes(&at.notes)
    }
}

fn connect(settings: &mut Value, command: &str, at: &Places) -> Done {
    if settings["autoMemoryEnabled"] == false {
        return Err("Claude Code's automatic memory is turned off in your settings (autoMemoryEnabled). Turn it on first, because Threadline builds on it".into());
    }
    if settings["disableAllHooks"] == true {
        return Err("Hooks are turned off in your Claude Code settings (disableAllHooks). Turn them on first".into());
    }
    if let Some(folder) = settings[FOLDER_SETTING].as_str()
        && !is_notes(folder, at)
    {
        return Err(format!(
            "Claude Code already keeps its notes in a folder you chose ({folder}). Setup will not take that over. Remove \"{FOLDER_SETTING}\" from your settings if you want to use Threadline instead"
        ));
    }
    drop_hooks(settings);
    let Some(all) = settings.as_object_mut() else {
        return Err("Unexpected settings".into());
    };
    // A setting that already means your folder stays written the way you wrote it.
    if !(at.yours && all.contains_key(FOLDER_SETTING)) {
        all.insert(FOLDER_SETTING.into(), slashes(&at.notes).into());
    }
    let hooks = all.entry("hooks").or_insert_with(|| json!({}));
    let Some(hooks) = hooks.as_object_mut() else {
        return Err("The \"hooks\" part of your Claude Code settings is not in the expected form, so nothing was changed".into());
    };
    for (event, matcher, seconds, background) in HOOKS {
        let mut hook = json!({ "type": "command", "command": command, "timeout": seconds });
        if background {
            hook["async"] = true.into();
        }
        let mut group = Map::new();
        if let Some(m) = matcher {
            group.insert("matcher".into(), m.into());
        }
        group.insert("hooks".into(), json!([hook]));
        let Some(list) = hooks
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
        else {
            return Err(format!(
                "The \"{event}\" hooks in your settings are not in the expected form, so nothing was changed"
            ));
        };
        list.push(Value::Object(group));
    }
    Ok(())
}

fn disconnect(settings: &mut Value, at: &Places) {
    drop_hooks(settings);
    let mine = !at.keep_setting
        && settings[FOLDER_SETTING]
            .as_str()
            .is_some_and(|f| is_notes(f, at));
    if mine && let Some(all) = settings.as_object_mut() {
        all.shift_remove(FOLDER_SETTING);
    }
}

/// Takes out our hooks, and whatever is left empty by doing so. Everything else keeps its place.
fn drop_hooks(settings: &mut Value) {
    let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut changed = false;
    events.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let before = groups.len();
        groups.retain_mut(|group| {
            let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let had = hooks.len();
            hooks.retain(|h| !ours(h));
            had == hooks.len() || !hooks.is_empty()
        });
        changed |= groups.len() != before;
        groups.len() == before || !groups.is_empty()
    });
    let empty = events.is_empty();
    if changed
        && empty
        && let Some(all) = settings.as_object_mut()
    {
        all.shift_remove("hooks");
    }
}

// ---------- files and programs ----------

fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn hook_command(root: &Path) -> String {
    format!("\"{}/bin/{PROGRAM}\" hook", slashes(root))
}

/// Returns where Node.js is.
fn check_node() -> Done<String> {
    let missing = "Meaning search needs Node.js 22 or newer. Get it from https://nodejs.org, then run setup again";
    let out = Command::new("node")
        .args(["-p", "process.versions.node + ' ' + process.execPath"])
        .output()
        .map_err(|_| missing)?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (version, place) = text.trim().split_once(' ').ok_or(missing)?;
    let major = version
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok());
    if major.is_some_and(|m| m >= 22) {
        Ok(place.to_owned())
    } else {
        Err(missing.into())
    }
}

/// The folder this program was started from: `bin/` and `app/` side by side.
fn source() -> Done<PathBuf> {
    let exe = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| e.to_string())?;
    exe.parent()
        .and_then(Path::parent)
        .filter(|d| {
            ["app/helper.mjs", "app/model.mjs", "app/learned.json", "app/icon.ico"]
                .iter()
                .all(|f| d.join(f).exists())
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| "Run setup from the complete folder you downloaded, or build one with: cargo run --example package".into())
}

fn copy_program(from: &Path, root: &Path) -> io::Result<()> {
    if fs::canonicalize(root).is_ok_and(|r| r == from) {
        return Ok(()); // setup was run again from the installed copy
    }
    let (bin, app) = (root.join("bin"), root.join("app"));
    fs::create_dir_all(&bin)?;
    if app.exists() {
        fs::remove_dir_all(&app)?;
    }
    copy_folder(&from.join("app"), &app)?;
    let _ = fs::remove_file(bin.join("core.wasm")); // from versions that ran on Node.js
    // A program in use can be renamed but not overwritten on Windows.
    let (program, old) = (bin.join(PROGRAM), bin.join("previous"));
    let _ = fs::remove_file(&old);
    if program.exists() {
        fs::rename(&program, &old)?;
    }
    fs::copy(from.join("bin").join(PROGRAM), &program)?;
    let _ = fs::remove_file(&old);
    Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Only you can open the folder. On Windows your user folder is already private to your account.
#[cfg_attr(windows, expect(unused_variables, reason = "nothing to do on Windows"))]
fn private(folder: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
    }
}

fn earlier_notes(projects: &Path) -> usize {
    fs::read_dir(projects).map_or(0, |all| {
        all.flatten()
            .filter(|p| p.path().join("memory/MEMORY.md").exists())
            .count()
    })
}

fn find_qmd(given: Option<PathBuf>) -> Done<PathBuf> {
    let found = given.or_else(|| {
        let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
        let out = Command::new(npm).args(["root", "-g"]).output().ok()?;
        Some(
            PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
                .join("@tobilu")
                .join("qmd"),
        )
    });
    found
        .filter(|p| p.join("dist/llm.js").exists())
        .ok_or_else(|| "QMD was not found. Install it with: npm install -g @tobilu/qmd@2.9.0\nThen run setup again, or leave out --meaning-search".into())
}

/// Changes one entry in Threadline's own small settings file and keeps the others.
fn configure(root: &Path, name: &str, value: Option<Value>) -> Done {
    let file = root.join("config.json");
    let mut all = fs::read(&file)
        .ok()
        .and_then(|t| serde_json::from_slice::<Map<String, Value>>(&t).ok())
        .unwrap_or_default();
    match value {
        Some(v) => all.insert(name.into(), v),
        None => all.remove(name),
    };
    fs::write(&file, Value::Object(all).to_string()).map_err(|e| e.to_string())
}

fn turn_on_meaning(root: &Path, qmd: &Path) -> Done {
    configure(root, "qmd", Some(slashes(qmd).into()))?;
    println!("\nPreparing meaning search...");
    let ok = Command::new("node")
        .arg(root.join("app").join("helper.mjs"))
        .arg("prepare")
        .status();
    if !ok.is_ok_and(|s| s.success()) {
        configure(root, "qmd", None)?;
        println!(
            "Meaning search could not start, so it stays off. Everything else works without it."
        );
    }
    Ok(())
}

fn desktop_shortcut(root: &Path, wanted: bool) -> Done {
    if !cfg!(windows) {
        if wanted {
            println!("Desktop shortcuts are only made on Windows for now.");
        }
        return Ok(());
    }
    // Values are passed as environment variables, so nothing in a path can run as a command.
    let script = "$f = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Threadline.lnk'
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($f)
if ($env:TL_WANTED -eq '1') { $s.TargetPath = \"$env:SystemRoot\\System32\\conhost.exe\"; $s.Arguments = '--headless \"' + $env:TL_EXE + '\" open'; $s.IconLocation = $env:TL_ICON; $s.Save() }
elseif ((Test-Path -LiteralPath $f) -and $s.Arguments.Contains($env:TL_EXE)) { Remove-Item -LiteralPath $f }";
    let made = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TL_WANTED", if wanted { "1" } else { "0" })
        .env("TL_EXE", root.join("bin").join(PROGRAM))
        .env("TL_ICON", root.join("app").join("icon.ico"))
        .status();
    if wanted && !made.is_ok_and(|s| s.success()) {
        println!("The desktop shortcut could not be made. Everything else is ready.");
    }
    Ok(())
}

fn gone(result: io::Result<()>) -> Done {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(format!("Could not remove everything: {e}"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMAND: &str = "\"C:/home/me/.threadline/bin/threadline.exe\" hook";
    const NOTES: &str = "C:/home/me/.threadline/memory";

    fn at() -> Places {
        Places {
            home: "C:/home/me".into(),
            root: "C:/home/me/.threadline".into(),
            notes: NOTES.into(),
            yours: false,
            keep_setting: false,
            settings: PathBuf::new(),
            projects: PathBuf::new(),
        }
    }

    fn someone_elses() -> Value {
        json!({ "model": "opus", "hooks": {
            "Stop": [], "SessionStart": [{ "hooks": [{ "type": "command", "command": "other start" }] }],
            "PostToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "threadline-lookalike" }] }] }, "theme": "dark" })
    }

    #[test]
    fn removing_puts_settings_back_exactly() {
        for before in [json!({}), json!({ "hooks": {} }), someone_elses()] {
            let mut s = before.clone();
            connect(&mut s, COMMAND, &at()).unwrap();
            assert_eq!(s.to_string().matches("bin/threadline.exe").count(), 6);
            let once = s.clone();
            connect(&mut s, COMMAND, &at()).unwrap();
            assert_eq!(s, once, "setting up twice changes nothing more");
            disconnect(&mut s, &at());
            let expected = if before == json!({ "hooks": {} }) {
                json!({})
            } else {
                before
            };
            assert_eq!(s.to_string(), expected.to_string(), "order is kept too");
        }
    }

    #[test]
    fn refuses_to_take_over_or_guess() {
        for mut s in [
            json!({ "autoMemoryDirectory": "~/my-notes" }),
            json!({ "autoMemoryEnabled": false }),
            json!({ "disableAllHooks": true }),
            json!({ "hooks": [] }),
            json!({ "hooks": { "SessionEnd": "x" } }),
        ] {
            assert!(connect(&mut s, COMMAND, &at()).is_err(), "{s}");
        }
        let mut s = json!({ "autoMemoryDirectory": "~/my-notes" });
        disconnect(&mut s, &at());
        assert_eq!(s["autoMemoryDirectory"], "~/my-notes");
    }

    #[test]
    fn a_folder_you_named_is_matched_however_it_is_spelled() {
        let at = Places {
            notes: "C:/home/me/my-notes".into(),
            yours: true,
            keep_setting: true,
            ..at()
        };
        for spelled in ["~/my-notes", "C:/home/me/my-notes/"] {
            let before = json!({ "autoMemoryDirectory": spelled });
            let mut s = before.clone();
            connect(&mut s, COMMAND, &at).unwrap();
            assert_eq!(s["autoMemoryDirectory"], spelled, "left as you wrote it");
            disconnect(&mut s, &at);
            assert_eq!(s, before, "it was yours before setup, so it stays");
        }
        let mut s = json!({ "autoMemoryDirectory": "~/other-notes" });
        assert!(connect(&mut s, COMMAND, &at).is_err());
        let added = Places {
            keep_setting: false,
            ..at
        };
        let mut s = json!({});
        connect(&mut s, COMMAND, &added).unwrap();
        disconnect(&mut s, &added);
        assert_eq!(s, json!({}), "what setup added, removing takes out");
    }
}
