# Changes

## 0.1.0-alpha.1

First public version. Formerly called Twicetold.

Since the first private build:
- Meaning search finds far more of the right notes without showing more unrelated ones, and takes one step per message instead of two.
- Many more corrections are noticed, with fewer false alarms.
- Passwords in more kinds of sentences are removed, such as "my password is sunshine".
- Meaning search always uses the model on your computer, even if QMD is set to use an online one.
- The record of your notes has a spare, in case the first is damaged.
- One unreadable chat or note no longer stops the rest.
- It works when your home folder is reached through a link. Before, it silently did nothing, on any system.
- It is one Rust program now. Node.js is needed only for meaning search, and the npm package `yaml` is gone.
- A request you made once is now really noted, so asking again in a later chat is enough. Before, it was forgotten.
- More kinds of keys, and password labels in more languages, are recognised.
- Removing Threadline also closes its page.
- A new design for the page, which notices by itself when a note changes.
- After an update, opening Threadline always shows the new version, even if the old one was open a moment ago.
- Search opens over the page and also finds notes about a similar idea when meaning search is on.
- `setup --notes` uses a folder of notes you already have, and removing never deletes it.
- The page can switch an optional code helper (Serena, Windows) on or off for each project.
- A note is rewritten only when something about it changes, and header lines Threadline does not know are kept.
- The Linux program is self-contained, so it should not depend on your version of Linux.
