mod hook;
mod page;
mod serena;
mod setup;

use std::process::ExitCode;
use threadline::engine::Engine;

const HELP: &str = "\
Threadline: memory for Claude Code that you can read, question and correct

  threadline setup     Install it for your account and connect it to Claude Code
      --dry-run            Show what would change, and change nothing
      --meaning-search     Also find notes by meaning (needs QMD, see the README)
      --qmd <folder>       The same, with QMD installed in this folder
      --notes <folder>     Use a folder of notes you already have. Removing never deletes it
      --serena <folder>    Add the code helper page (Windows, see the README)
      --desktop-shortcut   Add a desktop shortcut to the page (Windows)
  threadline open      Open the page where you read and change what is remembered
  threadline doctor    Check that everything works
  threadline remove    Disconnect and uninstall it. Your notes are kept
      --erase-memories     Also erase your notes
  threadline list | search <words> | show <name>
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let done = match args.first().map(String::as_str) {
        Some("hook") => {
            hook::run();
            Ok(())
        }
        Some("setup") => setup::install(rest),
        Some("remove") => setup::remove(rest),
        Some("open") => page::open(rest),
        Some("--version" | "-V") => {
            println!("threadline {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        None | Some("help" | "--help" | "-h") => {
            print!("{HELP}");
            Ok(())
        }
        Some(_) => Engine::new()
            .and_then(|e| e.command(&args, || hook::awake(&e.store)))
            .map(|text| println!("{text}")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}
