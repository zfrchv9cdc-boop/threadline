# Threadline

**Memory for Claude Code that you can read, question and correct.**

Claude Code can already keep notes about how you work. Threadline decides which of those notes to trust. A one-off request does not become a rule. It has to be told twice, or you have to say you mean it.

> **Alpha.** Real chats have been tried on one Windows 11 computer only. The automatic checks of the earlier JavaScript version pass on Windows, Linux and macOS (Apple silicon). The Rust version has passed on Windows and Linux, and has not been tried on macOS yet. Expect rough edges, and read [what it changes](#what-it-changes-on-your-computer) first.

## What it does

- **Asks before making a habit.** A preference counts only if you said it should last ("from now on"), said it in two chats, or approved it.
- **Checks who said what.** When Claude claims to be quoting you, Threadline looks for those words in your own messages. No match, no trust.
- **Lets notes grow old.** Lessons are questioned after 90 days, and facts about a project after 60. One contradiction stops a lesson from being used. Your own preferences stay until you change them.
- **Notices corrections.** If you correct Claude and nothing is written down, the page asks what it should do next time.
- **Takes out passwords.** Common kinds of passwords, keys and card numbers are replaced with `[removed]`. This is a safety net, not a guarantee.
- **Gives you a plain page** to read, change, forget or erase anything.

It makes no extra calls to an AI model. Recalled notes add at most 600 characters to a message, and a start file of at most 1,500 bytes is read in each chat.

## How well it works

Measured on 23 December 2026 with 280 invented messages, written by a separate writer who saw neither the program nor the other samples. You can run the test yourself: `tests/meaning.eval.mjs` in the source code. A sample this small is only a guide. The numbers were first measured on the earlier JavaScript engine; the Rust engine gave the same with meaning search and with words only, on Windows.

| | Words only | With meaning search |
|---|---|---|
| Right note found when the message only hinted at it | 5 of 60 | **54 of 60** |
| A note shown for a message that did not call for it | 0 of 80 | 10 of 80 |
| Corrections noticed | 5 of 60 | **54 of 60** |
| Ordinary messages taken for corrections | 1 of 80 | 4 of 80 |

Expect less in daily use. Over all five samples, 133 of 163 notes were found (82%). [How it was measured](docs/testing.md) has every number, including the poorer ones. **Without meaning search it finds a note only when your message shares words with it.** Your confirmed preferences do not depend on this: as many as fit are in the start file that Claude reads in every chat. Notes that say when they apply are found more often.

## Install

You need [Claude Code](https://code.claude.com/docs). Nothing else.

**Windows:** unpack the zip, open a terminal in that folder, and look before you leap:

```powershell
.\bin\threadline.exe setup --dry-run
.\bin\threadline.exe setup --desktop-shortcut
```

The program is not signed, so Windows may warn you about it. If you would rather not trust a downloaded program, build it yourself.

**Build it yourself (any system):** you need [Rust](https://rustup.rs) 1.88 or newer.

```sh
rustup target add x86_64-unknown-linux-musl   # only on Linux
cargo run --example package
```

Then run `setup` from the new folder inside `dist`. On Windows, a very long folder path can stop the build. Use a short one, such as `C:\src\threadline`.

**Meaning search (optional).** It uses [QMD](https://github.com/tobi/qmd), which downloads a language model of about 300 MB from Hugging Face. It always uses the model on your own computer, even if you set QMD up to use an online one. It uses roughly 300 to 400 MB of memory while you chat.

This part needs [Node.js](https://nodejs.org) 22 or newer, because QMD does.

```sh
npm install -g @tobilu/qmd@2.9.0
threadline setup --meaning-search
```

**A notes folder you already have (optional).**

```sh
threadline setup --notes <folder>
```

Threadline then keeps its notes there. If Claude Code is already set to that folder, the setting stays as you wrote it. Like any notes in use, they can be edited: Threadline records details such as a status in a note's header, the list in `MEMORY.md` is rewritten, and a `.state` folder is added. A note with nothing to change is not rewritten, and header lines Threadline does not know are kept. Back the folder up first. `remove` never deletes it, even with `--erase-memories`.

**Code helper (optional, Windows only).** If you have [Serena](https://github.com/oraios/serena) installed with a switch script, the page can turn it on or off for each project. `--serena <folder>` names the folder that holds `bin/serena.exe` and `serena-home/serena.ps1`. The script is run as `serena.ps1 on|off <project folder>`, and must add or remove `mcpServers.serena` for that project in Claude Code's `.claude.json`. Threadline includes neither Serena nor the script. Without them the page shows no code helper.

Setup does not add `threadline` to your PATH. It prints the full path to use.

## What it changes on your computer

| Where | What |
|---|---|
| `~/.threadline/` | The program and your notes, as ordinary Markdown files (or your own folder, with `--notes`) |
| `~/.claude/settings.json` | Six [hooks](https://code.claude.com/docs/en/hooks) (commands Claude Code runs at set moments), and `autoMemoryDirectory` pointing to the notes folder (`~/.threadline/memory` unless you named one). A copy of the old file is saved beside it |

- Claude's existing notes for each project are not touched, but **Claude will not read them while Threadline is installed**. Removing it brings them back.
- Setup stops, and changes nothing, if Claude Code is set to a notes folder you did not name with `--notes`, or you turned automatic memory off, or have a settings file it cannot read.

## Remove

```sh
threadline remove                    # keeps your notes
threadline remove --erase-memories   # erases them too, unless they are in your own folder
```

On Windows, run it from the folder you unpacked, because a program cannot delete itself.

## Good to know

- **Claude is not locked out.** Claude can run commands as you, so it could change these files. The rules guard against honest mistakes, not a determined attacker.
- **Tried with chats from the Claude desktop app only.** In a plain terminal, Threadline may not recognise that a message was typed by you. Then even a clear "from now on" waits as a question on the page until you approve it. The same is true for scripted chats (`claude -p`), on purpose.
- It relies on how Claude Code stores chats, which is not documented and may change. If that happens, new notes stay unconfirmed until you approve them.
- Signs of a correction are English phrases unless meaning search is on. The page is in English only.
- The page has not been tested with a screen reader.

More: [privacy](PRIVACY.md) · [security](SECURITY.md) · [how it is tested](docs/testing.md) · [other tools to consider](docs/alternatives.md) · [helping out](CONTRIBUTING.md)

## Licence

[MIT](LICENSE). Parts by others are listed in [THIRD_PARTY.md](THIRD_PARTY.md).

Threadline is an independent project. It is not made, endorsed or supported by Anthropic. Claude and Claude Code are trademarks of Anthropic.
