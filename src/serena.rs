//! Switching Serena, the optional code helper, on or off for one project folder.
//! Threadline does not install it. `serena` in Threadline's config.json names the folder that holds
//! `bin/serena.exe` and the switch, `serena-home/serena.ps1`. Without it there is no code helper.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const ABSENT: &str = "The code helper isn't installed on this computer";

pub struct Helper {
    /// Threadline's own settings.
    config: PathBuf,
    /// Claude Code's `.claude.json`, which records where Serena is on.
    claude: PathBuf,
    user: PathBuf,
    /// Folders chosen with "Add a project" while the page has been open.
    picked: Mutex<Vec<String>>,
    switching: Mutex<()>,
}

fn key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Claude keeps project settings under the top folder of a Git project.
fn top_folder(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|a| a.join(".git").exists())
}

/// Folders Claude made for a single chat are not projects a person would recognise.
fn throwaway(k: &str, user: &str) -> bool {
    k.len() <= 2
        || k == user
        || [
            "/appdata/local/temp",
            "/scratch-workspaces/",
            "/scratch/",
            "/.claude/worktrees/",
            "/appdata/local/claude",
        ]
        .iter()
        .any(|p| k.contains(p))
}

/// The folder holding Serena, if the settings name one that is complete. The switch is a `PowerShell`
/// script, so there is none outside Windows.
pub fn found(folder: &Path) -> bool {
    cfg!(windows)
        && folder.join("bin/serena.exe").is_file()
        && folder.join("serena-home/serena.ps1").is_file()
}

/// A command that never flashes a console window.
fn hidden(program: &str) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c
}

impl Helper {
    pub fn new(home: &Path) -> Self {
        let claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map_or_else(|| home.to_path_buf(), PathBuf::from)
            .join(".claude.json");
        Helper {
            config: home.join(".threadline").join("config.json"),
            claude,
            user: home.to_path_buf(),
            picked: Mutex::default(),
            switching: Mutex::default(),
        }
    }

    fn tools(&self) -> Option<PathBuf> {
        let config: Value = serde_json::from_slice(&std::fs::read(&self.config).ok()?).ok()?;
        Some(PathBuf::from(config["serena"].as_str()?)).filter(|folder| found(folder))
    }

    pub fn state(&self) -> Result<Value, String> {
        if self.tools().is_none() {
            return Ok(json!({ "installed": false, "everywhere": false, "projects": [] }));
        }
        let text = std::fs::read(&self.claude).unwrap_or_else(|_| b"{}".to_vec());
        let config: Value = serde_json::from_slice(&text)
            .map_err(|_| "Claude is saving its settings right now. Try again in a moment")?;
        let user = key(&self.user.to_string_lossy());
        let empty = serde_json::Map::new();
        let projects = config["projects"].as_object().unwrap_or(&empty);
        let on_keys: Vec<String> = projects
            .iter()
            .filter(|(_, v)| !v["mcpServers"]["serena"].is_null())
            .map(|(p, _)| key(p))
            .collect();
        let picked = self
            .picked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();

        let mut found: BTreeMap<String, Value> = BTreeMap::new();
        for folder in projects.keys().chain(picked.iter()) {
            let k = key(folder);
            let on = on_keys.contains(&k)
                || top_folder(Path::new(folder))
                    .is_some_and(|t| on_keys.contains(&key(&t.to_string_lossy())));
            let chosen = picked.iter().any(|p| key(p) == k);
            if found.contains_key(&k)
                || !Path::new(folder).is_dir()
                || (!on && !chosen && throwaway(&k, &user))
            {
                continue;
            }
            let shown = if cfg!(windows) {
                folder.replace('/', "\\")
            } else {
                folder.clone()
            };
            let path = Path::new(&shown);
            let name = path
                .file_name()
                .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
            let inside = path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            found.insert(
                k,
                json!({ "path": shown, "name": name, "inside": inside, "on": on }),
            );
        }
        let mut list: Vec<Value> = found.into_values().collect();
        list.sort_by_key(|p| {
            (
                p["on"] != true,
                p["name"].as_str().unwrap_or("").to_lowercase(),
            )
        });
        Ok(json!({
            "installed": true,
            "everywhere": !config["mcpServers"]["serena"].is_null(),
            "projects": list,
        }))
    }

    fn is_on(state: &Value, folder: &str) -> Option<bool> {
        state["projects"]
            .as_array()?
            .iter()
            .find(|p| key(p["path"].as_str().unwrap_or("")) == key(folder))?["on"]
            .as_bool()
    }

    pub fn set(&self, folder: &str, on: bool) -> Result<Value, String> {
        let _one_at_a_time = self
            .switching
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let tools = self.tools().ok_or(ABSENT)?;
        // Only folders this page was offered can be switched.
        if Self::is_on(&self.state()?, folder).is_none() {
            return Err("Add that project again first".into());
        }
        let word = if on { "on" } else { "off" };
        let failed = format!(
            "The code helper could not be turned {word} for that project. Nothing was changed"
        );
        let mut child = hidden("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "RemoteSigned",
                "-File",
            ])
            .arg(tools.join("serena-home").join("serena.ps1"))
            .args([word, folder])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| failed.clone())?;
        let deadline = Instant::now() + Duration::from_secs(60);
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() > deadline {
                let _ = child.kill();
                return Err(failed);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Believe the settings file, not the script's exit.
        let state = self.state()?;
        // A folder switched off can drop out of the list only if it was a throwaway one.
        if Self::is_on(&state, folder).unwrap_or(false) != on {
            return Err(failed);
        }
        Ok(state)
    }

    /// Shows the Windows folder chooser. Returns the new state and the chosen folder ("" if cancelled).
    pub fn pick(&self) -> Result<Value, String> {
        const CHOOSE: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
            $o=New-Object Windows.Forms.Form -Property @{TopMost=$true}; $d=New-Object Windows.Forms.FolderBrowserDialog; \
            $d.Description='Choose a project folder'; $d.ShowNewFolderButton=$false; \
            if($d.ShowDialog($o) -eq 'OK'){$d.SelectedPath}";
        if self.tools().is_none() {
            return Err(ABSENT.into());
        }
        let out = hidden("powershell.exe")
            .args(["-NoProfile", "-STA", "-Command", CHOOSE])
            .output()
            .map_err(|_| "The folder chooser could not be opened")?;
        self.offer(
            String::from_utf8_lossy(&out.stdout)
                .trim()
                .trim_start_matches('\u{feff}'),
        )
    }

    fn offer(&self, chosen: &str) -> Result<Value, String> {
        if !chosen.is_empty() && Path::new(chosen).is_dir() {
            self.picked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(chosen.to_owned());
        }
        let mut state = self.state()?;
        state["chosen"] = chosen.into();
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keys_ignore_case_and_slashes() {
        assert_eq!(key("C:\\Work\\A\\Proj\\"), key("c:/work/a/proj"));
    }

    #[test]
    fn throwaway_folders_are_hidden() {
        let user = "c:/home/a";
        for hidden in [
            user,
            "c:",
            "c:/home/a/appdata/local/temp/x",
            "c:/home/a/x/scratch-workspaces/y",
        ] {
            assert!(throwaway(hidden, user), "{hidden}");
        }
        assert!(!throwaway("c:/home/a/documents/shop", user));
    }

    /// A pretend Serena: its switch writes the settings file the way Claude Code would.
    #[test]
    fn switches_only_offered_projects_and_needs_serena() {
        let home =
            std::env::temp_dir().join(format!("threadline-serena-test-{}", std::process::id()));
        let (tools, project) = (home.join("tools"), home.join("shop"));
        for folder in [
            home.join(".threadline"),
            tools.join("bin"),
            tools.join("serena-home"),
            project.clone(),
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        let helper = Helper {
            config: home.join(".threadline/config.json"),
            claude: home.join(".claude.json"),
            user: home.clone(),
            picked: Mutex::default(),
            switching: Mutex::default(),
        };
        let folder = project.to_string_lossy().into_owned();

        assert_eq!(helper.state().unwrap()["installed"], false);
        assert_eq!(helper.set(&folder, true).unwrap_err(), ABSENT);
        assert_eq!(helper.pick().unwrap_err(), ABSENT);

        fs::write(
            &helper.config,
            json!({ "serena": tools.to_string_lossy() }).to_string(),
        )
        .unwrap();
        fs::write(tools.join("bin/serena.exe"), "").unwrap();
        let settings = helper.claude.to_string_lossy().replace('\'', "''");
        fs::write(
            tools.join("serena-home/serena.ps1"),
            format!(
                "param($Action, $Project)\n$s = @{{}}; if ($Action -eq 'on') {{ $s = @{{ serena = @{{}} }} }}\n@{{ projects = @{{ $Project = @{{ mcpServers = $s }} }} }} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath '{settings}' -Encoding Ascii\n"
            ),
        )
        .unwrap();
        if cfg!(windows) {
            assert_eq!(helper.state().unwrap()["installed"], true);
            assert_eq!(
                helper.set(&folder, true).unwrap_err(),
                "Add that project again first"
            );
            let offered = helper.offer(&folder).unwrap();
            assert_eq!(offered["chosen"], folder.as_str());
            assert_eq!(offered["projects"][0]["name"], "shop");
            assert_eq!(offered["projects"][0]["on"], false);
            assert_eq!(
                helper.set(&folder, true).unwrap()["projects"][0]["on"],
                true
            );
            assert_eq!(
                helper.set(&folder, false).unwrap()["projects"][0]["on"],
                false
            );
        } else {
            assert_eq!(helper.state().unwrap()["installed"], false);
        }
        fs::remove_dir_all(&home).unwrap();
    }
}
