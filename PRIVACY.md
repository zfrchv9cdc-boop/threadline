# Privacy

Threadline has no account, no tracking and no server of its own.

**What it reads:** the message you just sent, errors from Claude's tools, and your saved Claude Code chats. It reads the chats to check quotes and to show where a note came from.

**What it keeps**, all in `~/.threadline/memory`, or in the folder you named with `setup --notes`:
- your notes, and the history of each one
- up to five corrections waiting for your answer, for up to 14 days
- for each chat, which notes were shown, corrections, and up to 20 short error lines, for 30 days

**What leaves your computer:**
- Notes that Claude reads become part of your chat, so they go to Anthropic (or whichever provider you use) like the rest of it.
- If you turn on meaning search, QMD downloads a model from Hugging Face. Your notes and messages are not sent there, and Threadline never uses an online model for this, even if QMD is set up to.

**What setup leaves behind:** a copy of your Claude settings from before setup, next to the original, named `settings.json.before-threadline-…`. If your settings hold keys, so does the copy. Removing Threadline tells you where it is, so that you can delete it.

**Limits:**
- Files are not encrypted. On macOS and Linux only your account can open them. On Windows they have the normal protection of your user folder.
- Erasing a note removes it from Threadline. The words can still be in your saved Claude chats and in your own backups.
- Password removal works by recognising common shapes and labels. Unusual ones can slip through. Do not type real passwords into chats.
