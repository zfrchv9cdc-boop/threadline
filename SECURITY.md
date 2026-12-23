# Security

This is an alpha by a small project, without an outside security review.

**Report a problem** privately with "Report a vulnerability" in this repository's Security tab. Please do not include real passwords or private notes.

**What it defends against**
- Web pages and other sites reaching the notes page: it listens on this computer only, checks where requests come from, needs a random key, and allows no outside scripts. The address it opens carries a code that works once and expires after a minute.
- Text inside a note running as code: notes are always shown as text.
- The page switching the optional code helper for any folder it likes: only folders offered on the page are accepted. The switch script named at setup runs with your rights.
- A note giving itself trust: trust is kept apart from the note files.
- Pasted text, tool output and other programs' messages passing as your words.

**What it does not defend against**
- Programs already running as you, including Claude itself. They can read and change the files.
- Every kind of password. See [PRIVACY.md](PRIVACY.md).
- Misleading notes. If Claude reads something harmful and saves it, the note stays unconfirmed, but it can still be shown to Claude, marked UNVERIFIED, when a matching error appears.
- Mistakes in Claude Code, Node.js or QMD.
